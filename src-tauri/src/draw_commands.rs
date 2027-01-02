use base64::{engine::general_purpose, Engine as _};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageEncoder};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::divoom_api::{
    discover_devices_at, get_5lcd_info_at, send_command, send_command_with_timeout,
};
use crate::divoom_protocol::{self as proto, CLOUD_BASE_URL};
use crate::gif_frames;
use crate::models::LcdInfoResponse;

/// Times Gate LCD side, in pixels.
const LCD_SIZE: u32 = 128;
const IMAGE_UPLOAD_TIMEOUT: Duration = Duration::from_secs(1);
const API_IMAGE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_API_IMAGE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageFit {
    Cover,
    Contain,
    Stretch,
}

/// Scales `img` onto an opaque black `size × size` RGBA canvas using `fit`.
/// Transparent pixels flatten cleanly onto black.
pub(crate) fn fit_image_to_canvas(img: &DynamicImage, size: u32, fit: ImageFit) -> image::RgbaImage {
    let mut canvas = image::RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 0, 255]));
    let src = img.to_rgba8();
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 || size == 0 {
        return canvas;
    }

    match fit {
        ImageFit::Stretch => {
            let resized = image::imageops::resize(&src, size, size, image::imageops::FilterType::Lanczos3);
            image::imageops::overlay(&mut canvas, &resized, 0, 0);
        }
        ImageFit::Cover => {
            let scale = (size as f64 / w as f64).max(size as f64 / h as f64);
            let new_w = ((w as f64 * scale).round() as u32).max(size);
            let new_h = ((h as f64 * scale).round() as u32).max(size);
            let resized = image::imageops::resize(&src, new_w, new_h, image::imageops::FilterType::Lanczos3);
            let crop_x = (new_w - size) / 2;
            let crop_y = (new_h - size) / 2;
            let cropped = image::imageops::crop_imm(&resized, crop_x, crop_y, size, size).to_image();
            image::imageops::overlay(&mut canvas, &cropped, 0, 0);
        }
        ImageFit::Contain => {
            let scale = (size as f64 / w as f64).min(size as f64 / h as f64);
            let new_w = ((w as f64 * scale).round() as u32).clamp(1, size);
            let new_h = ((h as f64 * scale).round() as u32).clamp(1, size);
            let resized = image::imageops::resize(&src, new_w, new_h, image::imageops::FilterType::Lanczos3);
            let offset_x = ((size - new_w) / 2) as i64;
            let offset_y = ((size - new_h) / 2) as i64;
            image::imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
        }
    }

    canvas
}

// The docs require PicID to grow with every animation sent, and the device
// skips a picture whose PicID repeats the last one it showed (seen on a Times
// Gate). A counter starting at a fixed value made the first picture after a
// restart (the saved screens) repeat the previous run's PicID, so it starts
// from the launch time: each run starts above the one before.
static PIC_ID_COUNTER: OnceLock<AtomicU32> = OnceLock::new();

/// Seconds since 2023-11-14: grows every run and stays far below `i32::MAX`.
fn initial_pic_id() -> u32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.saturating_sub(1_700_000_000).clamp(1000, u32::MAX as u64 / 2) as u32
}

fn get_next_pic_id() -> u32 {
    PIC_ID_COUNTER
        .get_or_init(|| AtomicU32::new(initial_pic_id()))
        .fetch_add(1, Ordering::Relaxed)
}

/// Per-screen generation counter so a newer upload (static, animated, or live)
/// supersedes an in-flight multi-frame animation instead of interleaving frames.
fn upload_seqs() -> &'static Mutex<HashMap<(String, u32), u64>> {
    static SEQS: OnceLock<Mutex<HashMap<(String, u32), u64>>> = OnceLock::new();
    SEQS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn bump_upload_seq(ip_address: &str, screen_index: u32) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut map = upload_seqs().lock().unwrap_or_else(|e| e.into_inner());
    map.insert((ip_address.to_string(), screen_index), seq);
    seq
}

fn is_current_upload(ip_address: &str, screen_index: u32, seq: u64) -> bool {
    let map = upload_seqs().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&(ip_address.to_string(), screen_index)).copied() == Some(seq)
}

/// Resizes to exactly `width`x`height` and encodes as JPEG (RGB, as the docs expect).
fn resize_image(img: DynamicImage, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let rgb = img
        .resize_exact(width, height, image::imageops::FilterType::Lanczos3)
        .to_rgb8();
    let mut buffer = Vec::new();
    JpegEncoder::new(&mut buffer)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ColorType::Rgb8)
        .map_err(|e| format!("Failed to encode image: {}", e))?;
    Ok(buffer)
}

async fn load_image_from_url(url: &str) -> Result<DynamicImage, String> {
    let bytes = download_image(url).await?;
    image::load_from_memory(&bytes).map_err(|e| format!("Failed to decode image: {}", e))
}

async fn download_image(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to download image: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Failed to download image: {}", response.status()));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read image bytes: {}", e))?;

    Ok(bytes.to_vec())
}

/// Downloads an image for the local HTTP API, validating scheme, timeout, and size cap.
pub(crate) async fn download_image_bytes(url: &str) -> Result<Vec<u8>, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Image URL must start with http:// or https://".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(API_IMAGE_DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    let mut response = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| format!("Failed to download image: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Failed to download image: {}", response.status()));
    }

    if let Some(len) = response.content_length() {
        if len as usize > MAX_API_IMAGE_BYTES {
            return Err("Image exceeds maximum size (10 MiB)".to_string());
        }
    }

    let mut buf = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("Failed to read image bytes: {}", e))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_API_IMAGE_BYTES {
            return Err("Image exceeds maximum size (10 MiB)".to_string());
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

/// Strips an optional `data:<mime>;base64,` prefix and decodes.
pub(crate) fn decode_base64_image(data: &str) -> Result<DynamicImage, String> {
    let b64 = data.split_once(";base64,").map_or(data, |(_, b64)| b64);
    let bytes = general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("Invalid image data: {}", e))?;
    image::load_from_memory(&bytes).map_err(|e| format!("Failed to decode image: {}", e))
}

fn load_image_from_file(file_path: &str) -> Result<DynamicImage, String> {
    image::open(Path::new(file_path)).map_err(|e| format!("Failed to open image file: {}", e))
}

async fn send_image(ip_address: &str, screen_index: u32, img: DynamicImage) -> Result<(), String> {
    bump_upload_seq(ip_address, screen_index);
    // A static picture replaces the screen's live values, if it had any.
    crate::live_screen::forget(ip_address, screen_index);
    let jpeg = resize_image(img, LCD_SIZE, LCD_SIZE)?;
    let payload = proto::send_http_gif(
        screen_index,
        get_next_pic_id(),
        LCD_SIZE,
        &general_purpose::STANDARD.encode(&jpeg),
    );

    let result = send_command_with_timeout(ip_address, &payload, IMAGE_UPLOAD_TIMEOUT)
        .await
        .map(|_| ())
        .map_err(|e| format!("Failed to send image command: {}", e));

    #[cfg(all(debug_assertions, not(test)))]
    dump_sent_image(ip_address, screen_index, &jpeg, &result);

    if result.is_ok() {
        crate::screen_state::set_image(ip_address, screen_index, jpeg);
    }

    result
}

/// Dev builds only: keeps the exact JPEG sent to each screen, plus a log line
/// with the device's answer, so a webcam photo of the device can be compared
/// with what was actually sent. Files: `<temp>/divoom-monitor/sent/`.
#[cfg(all(debug_assertions, not(test)))]
fn dump_sent_image(ip_address: &str, screen_index: u32, jpeg: &[u8], result: &Result<(), String>) {
    use std::io::Write;

    let dir = std::env::temp_dir().join("divoom-monitor").join("sent");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = std::fs::write(dir.join(format!("screen{}.jpg", screen_index)), jpeg);

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let status = match result {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error: {}", e),
    };
    if let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("log.txt"))
    {
        let _ = writeln!(log, "{} ip={} screen={} {}", ts, ip_address, screen_index, status);
    }
}

#[tauri::command]
pub async fn upload_image_from_url(
    ip_address: String,
    screen_index: u32,
    url: String,
) -> Result<(), String> {
    let img = load_image_from_url(&url).await?;
    send_image(&ip_address, screen_index, img).await
}

#[tauri::command]
pub async fn upload_image_from_file(
    ip_address: String,
    screen_index: u32,
    file_path: String,
) -> Result<(), String> {
    let img = load_image_from_file(&file_path)?;
    send_image(&ip_address, screen_index, img).await
}

/// Sends a screen the frontend composed itself (image + texts drawn on a
/// canvas). `data` is base64, optionally as a `data:` URL.
#[tauri::command]
pub async fn upload_image_data(
    ip_address: String,
    screen_index: u32,
    data: String,
) -> Result<(), String> {
    let img = decode_base64_image(&data)?;
    send_image(&ip_address, screen_index, img).await
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AnimatedUploadResult {
    pub total_frames: usize,
    pub sent_frames: usize,
    pub truncated: bool,
}

async fn upload_decoded_animation(
    ip_address: &str,
    screen_index: u32,
    seq: u64,
    anim: gif_frames::DecodedAnimation,
) -> Result<AnimatedUploadResult, String> {
    let (jpegs_b64, preview_gif, speed_ms, total_frames, truncated) =
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let speed_ms = anim.average_delay_ms();
            let mut jpegs_b64 = Vec::with_capacity(anim.frames.len());
            for frame in &anim.frames {
                let jpeg = gif_frames::encode_frame_jpeg(&frame.rgba)?;
                jpegs_b64.push(general_purpose::STANDARD.encode(&jpeg));
            }
            let preview_gif = if anim.frames.len() > 1 {
                gif_frames::encode_animated_gif(&anim.frames).ok()
            } else {
                None
            };
            Ok((jpegs_b64, preview_gif, speed_ms, anim.total_frames, anim.truncated))
        })
        .await
        .map_err(|e| format!("Failed to process animated GIF: {}", e))??;

    let sent_frames = jpegs_b64.len();
    let pic_num = sent_frames as u32;
    let pic_id = get_next_pic_id();

    for (offset, jpeg_b64) in jpegs_b64.iter().enumerate() {
        if !is_current_upload(ip_address, screen_index, seq) {
            return Ok(AnimatedUploadResult {
                total_frames,
                sent_frames: offset,
                truncated,
            });
        }
        let payload = proto::send_http_gif_frame(
            screen_index,
            pic_id,
            LCD_SIZE,
            pic_num,
            offset as u32,
            speed_ms,
            jpeg_b64,
        );
        send_command_with_timeout(ip_address, &payload, IMAGE_UPLOAD_TIMEOUT)
            .await
            .map_err(|e| format!("Failed to send frame {}/{}: {}", offset + 1, pic_num, e))?;
    }

    if is_current_upload(ip_address, screen_index, seq) {
        if let Some(gif) = preview_gif {
            crate::screen_state::set_gif(ip_address, screen_index, gif);
        } else if let Some(first_b64) = jpegs_b64.first() {
            if let Ok(jpeg) = general_purpose::STANDARD.decode(first_b64) {
                crate::screen_state::set_image(ip_address, screen_index, jpeg);
            }
        }
    }

    Ok(AnimatedUploadResult {
        total_frames,
        sent_frames,
        truncated,
    })
}

/// Sends raw image bytes (static PNG/JPEG/WebP/BMP/GIF or animated GIF) to a
/// screen. Returns `Some(AnimatedUploadResult)` when multiple GIF frames were sent.
pub(crate) async fn send_image_bytes(
    ip_address: &str,
    screen_index: u32,
    bytes: Vec<u8>,
    fit: ImageFit,
) -> Result<Option<AnimatedUploadResult>, String> {
    if gif_frames::is_gif(&bytes) {
        let anim = tokio::task::spawn_blocking(move || {
            gif_frames::decode_gif_frames(&bytes, None, LCD_SIZE)
        })
        .await
        .map_err(|e| format!("Failed to process animated GIF: {}", e))??;

        if anim.frames.len() > 1 {
            let seq = bump_upload_seq(ip_address, screen_index);
            crate::live_screen::forget(ip_address, screen_index);
            let res = upload_decoded_animation(ip_address, screen_index, seq, anim).await?;
            return Ok(Some(res));
        }
        let rgba = anim.frames.into_iter().next().unwrap().rgba;
        send_image(ip_address, screen_index, DynamicImage::ImageRgba8(rgba)).await?;
        return Ok(None);
    }

    let canvas = tokio::task::spawn_blocking(move || -> Result<image::RgbaImage, String> {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode image: {}", e))?;
        Ok(fit_image_to_canvas(&img, LCD_SIZE, fit))
    })
    .await
    .map_err(|e| format!("Failed to process image: {}", e))??;

    send_image(ip_address, screen_index, DynamicImage::ImageRgba8(canvas)).await?;
    Ok(None)
}

/// Decodes an animated GIF (`data`), draws an optional transparent 128 × 128
/// PNG text `overlay` over every frame, caps the frame count to
/// `gif_frames::MAX_GIF_FRAMES`, and sends all frames sequentially with
/// `Draw/SendHttpGif` under one `PicID`.
#[tauri::command]
pub async fn upload_animated_image(
    ip_address: String,
    screen_index: u32,
    data: String,
    overlay: Option<String>,
) -> Result<AnimatedUploadResult, String> {
    let seq = bump_upload_seq(&ip_address, screen_index);
    crate::live_screen::forget(&ip_address, screen_index);

    let anim = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let bytes = gif_frames::decode_base64_bytes(&data)?;
        let text_overlay = gif_frames::decode_overlay(overlay.as_deref(), LCD_SIZE)?;
        gif_frames::decode_gif_frames(&bytes, text_overlay.as_ref(), LCD_SIZE)
    })
    .await
    .map_err(|e| format!("Failed to process animated GIF: {}", e))??;

    upload_decoded_animation(&ip_address, screen_index, seq, anim).await
}

fn encode_preview_jpeg(rgba: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let rgb = DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
    let mut buffer = Vec::new();
    JpegEncoder::new(&mut buffer)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ColorType::Rgb8)
        .map_err(|e| format!("Failed to encode preview JPEG: {}", e))?;
    Ok(buffer)
}

fn rgba_to_rgb888_base64(rgba: &image::RgbaImage) -> String {
    let rgb = DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
    general_purpose::STANDARD.encode(rgb.as_raw())
}

/// Sends raw image bytes (static or animated GIF) to single-screen Pixoo/Ditoo
/// devices using `Draw/SendHttpGif` without `LcdArray` and raw RGB888 `PicData`.
pub(crate) async fn send_pixoo_image_bytes(
    ip_address: &str,
    canvas_size: u32,
    bytes: Vec<u8>,
    fit: ImageFit,
    overlay: Option<&str>,
) -> Result<Option<AnimatedUploadResult>, String> {
    let size = canvas_size.clamp(16, 128);
    let seq = bump_upload_seq(ip_address, 0);
    crate::live_screen::forget(ip_address, 0);

    let overlay_owned = overlay.map(String::from);
    if gif_frames::is_gif(&bytes) {
        let anim = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let text_overlay = gif_frames::decode_overlay(overlay_owned.as_deref(), size)?;
            gif_frames::decode_gif_frames(&bytes, text_overlay.as_ref(), size)
        })
        .await
        .map_err(|e| format!("Failed to process animated GIF: {}", e))??;

        let is_animated = anim.frames.len() > 1;
        let total_frames = anim.total_frames;
        let truncated = anim.truncated;
        let speed_ms = anim.average_delay_ms();
        let (rgb_frames, preview_gif, first_jpeg) =
            tokio::task::spawn_blocking(move || -> Result<_, String> {
                let rgb_frames: Vec<String> = anim
                    .frames
                    .iter()
                    .map(|f| rgba_to_rgb888_base64(&f.rgba))
                    .collect();
                let preview_gif = if anim.frames.len() > 1 {
                    gif_frames::encode_animated_gif(&anim.frames).ok()
                } else {
                    None
                };
                let first_jpeg = anim
                    .frames
                    .first()
                    .map(|f| encode_preview_jpeg(&f.rgba))
                    .transpose()?;
                Ok((rgb_frames, preview_gif, first_jpeg))
            })
            .await
            .map_err(|e| format!("Failed to encode Pixoo frames: {}", e))??;

        let pic_num = rgb_frames.len() as u32;
        let pic_id = get_next_pic_id();
        for (offset, rgb_b64) in rgb_frames.iter().enumerate() {
            if !is_current_upload(ip_address, 0, seq) {
                return Ok(Some(AnimatedUploadResult {
                    total_frames,
                    sent_frames: offset,
                    truncated,
                }));
            }
            let payload = proto::send_pixoo_http_gif_frame(
                pic_id,
                size,
                pic_num,
                offset as u32,
                speed_ms,
                rgb_b64,
            );
            send_command_with_timeout(ip_address, &payload, IMAGE_UPLOAD_TIMEOUT)
                .await
                .map_err(|e| format!("Failed to send frame {}/{}: {}", offset + 1, pic_num, e))?;
        }

        if is_current_upload(ip_address, 0, seq) {
            if let Some(gif) = preview_gif {
                crate::screen_state::set_gif(ip_address, 0, gif);
            } else if let Some(jpeg) = first_jpeg {
                crate::screen_state::set_image(ip_address, 0, jpeg);
            }
        }

        return Ok(if is_animated {
            Some(AnimatedUploadResult {
                total_frames,
                sent_frames: pic_num as usize,
                truncated,
            })
        } else {
            None
        });
    }

    let (rgb_b64, preview_jpeg) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode image: {}", e))?;
        let mut canvas = fit_image_to_canvas(&img, size, fit);
        if let Some(ov) = gif_frames::decode_overlay(overlay_owned.as_deref(), size)? {
            image::imageops::overlay(&mut canvas, &ov, 0, 0);
        }
        let rgb_b64 = rgba_to_rgb888_base64(&canvas);
        let preview_jpeg = encode_preview_jpeg(&canvas)?;
        Ok((rgb_b64, preview_jpeg))
    })
    .await
    .map_err(|e| format!("Failed to process Pixoo image: {}", e))??;

    let payload = proto::send_pixoo_http_gif_frame(get_next_pic_id(), size, 1, 0, 1000, &rgb_b64);
    send_command_with_timeout(ip_address, &payload, IMAGE_UPLOAD_TIMEOUT)
        .await
        .map_err(|e| format!("Failed to send Pixoo image command: {}", e))?;
    if is_current_upload(ip_address, 0, seq) {
        crate::screen_state::set_image(ip_address, 0, preview_jpeg);
    }
    Ok(None)
}

#[tauri::command]
pub async fn upload_pixoo_image_data(
    ip_address: String,
    canvas_size: u32,
    data: String,
) -> Result<(), String> {
    let bytes = gif_frames::decode_base64_bytes(&data)?;
    send_pixoo_image_bytes(&ip_address, canvas_size, bytes, ImageFit::Stretch, None).await?;
    Ok(())
}

#[tauri::command]
pub async fn upload_pixoo_animated_image(
    ip_address: String,
    canvas_size: u32,
    data: String,
    overlay: Option<String>,
) -> Result<AnimatedUploadResult, String> {
    let bytes = gif_frames::decode_base64_bytes(&data)?;
    match send_pixoo_image_bytes(
        &ip_address,
        canvas_size,
        bytes,
        ImageFit::Stretch,
        overlay.as_deref(),
    )
    .await?
    {
        Some(res) => Ok(res),
        None => Ok(AnimatedUploadResult {
            total_frames: 1,
            sent_frames: 1,
            truncated: false,
        }),
    }
}

/// Downloads an image for the frontend canvas as a `data:` URL. Drawing a
/// cross-origin image directly would taint the canvas and block export.
#[tauri::command]
pub async fn fetch_image_base64(url: String) -> Result<String, String> {
    let bytes = download_image(&url).await?;
    if bytes.len() >= 8 && &bytes[..4] == b"DIVM" {
        return Ok(format!(
            "data:application/x-divoom-jpeg-gif;base64,{}",
            general_purpose::STANDARD.encode(&bytes)
        ));
    }
    let format = image::guess_format(&bytes)
        .map_err(|e| format!("Failed to decode image: {}", e))?;
    let mime = match format {
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::Jpeg => "image/jpeg",
        image::ImageFormat::Gif => "image/gif",
        image::ImageFormat::WebP => "image/webp",
        image::ImageFormat::Bmp => "image/bmp",
        _ => return Err(format!("Unsupported image format: {:?}", format)),
    };
    Ok(format!(
        "data:{};base64,{}",
        mime,
        general_purpose::STANDARD.encode(&bytes)
    ))
}

#[tauri::command]
pub async fn get_lcd_info(ip_address: String) -> Result<LcdInfoResponse, String> {
    get_lcd_info_from(CLOUD_BASE_URL, &ip_address).await
}

/// Looks the device up in the cloud by IP (to get its DeviceId), then fetches its channel info.
pub(crate) async fn get_lcd_info_from(
    cloud_base_url: &str,
    ip_address: &str,
) -> Result<LcdInfoResponse, String> {
    let devices = discover_devices_at(cloud_base_url).await?;

    let device_id = devices
        .iter()
        .find(|d| d.ip_address.as_deref() == Some(ip_address))
        .ok_or_else(|| format!("Device with IP {} not found", ip_address))?
        .device_id
        .ok_or("Device has no ID")?;

    get_5lcd_info_at(cloud_base_url, device_id).await
}

#[tauri::command]
pub async fn activate_pc_monitor(
    ip_address: String,
    device_id: u64,
    lcd_independence: u64,
    lcd_index: u32,
) -> Result<(), String> {
    let payload = proto::set_clock_select_id(
        device_id,
        lcd_independence,
        lcd_index,
        proto::PC_MONITOR_CLOCK_ID,
    );
    send_command(&ip_address, &payload)
        .await
        .map_err(|e| format!("Failed to activate PC monitor: {}", e))?;
    crate::screen_state::set_dial(&ip_address, lcd_index, proto::PC_MONITOR_CLOCK_ID);
    Ok(())
}

/// Puts dial `clock_id` back on one LCD (e.g. the one it showed before a game).
#[tauri::command]
pub async fn select_lcd_clock(
    ip_address: String,
    device_id: u64,
    lcd_independence: u64,
    lcd_index: u32,
    clock_id: u64,
) -> Result<(), String> {
    let payload = proto::set_clock_select_id(device_id, lcd_independence, lcd_index, clock_id);
    send_command(&ip_address, &payload)
        .await
        .map_err(|e| format!("Failed to select dial: {}", e))?;
    crate::screen_state::set_dial(&ip_address, lcd_index, clock_id);
    Ok(())
}

#[tauri::command]
pub async fn send_pc_metrics(
    ip_address: String,
    lcd_index: u32,
    disp_data: Vec<String>,
) -> Result<(), String> {
    send_command(&ip_address, &proto::update_pc_para_info(lcd_index, &disp_data))
        .await
        .map_err(|e| format!("Failed to send PC metrics: {}", e))?;
    crate::screen_state::set_pc_values(&ip_address, lcd_index, &disp_data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divoom_api::tests::host;
    use serde_json::{json, Value};
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn ok_device() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .mount(&server)
            .await;
        server
    }

    async fn sent_bodies(server: &MockServer) -> Vec<Value> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/post")
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect()
    }

    fn write_test_png(name: &str, w: u32, h: u32) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "divoom-test-{}-{}.png",
            std::process::id(),
            name
        ));
        image::RgbaImage::from_pixel(w, h, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        path
    }

    #[test]
    fn resize_image_produces_exact_size_jpeg() {
        let img = DynamicImage::new_rgba8(300, 50);
        let jpeg = resize_image(img, 128, 128).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "JPEG SOI marker");
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (128, 128));
    }

    #[test]
    fn pic_ids_increase() {
        let a = get_next_pic_id();
        let b = get_next_pic_id();
        assert!(b > a);
    }

    #[test]
    fn pic_ids_start_above_earlier_runs() {
        // A run started on 2026-11-29 would have started at about 95 million.
        assert!(initial_pic_id() > 95_000_000);
        assert!(initial_pic_id() < i32::MAX as u32);
    }

    #[tokio::test]
    async fn upload_image_from_file_sends_send_http_gif() {
        let server = ok_device().await;
        let png = write_test_png("upload", 64, 32);

        upload_image_from_file(host(&server), 3, png.to_string_lossy().into())
            .await
            .unwrap();
        let _ = std::fs::remove_file(&png);

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 1);
        let body = &bodies[0];
        assert_eq!(body["Command"], "Draw/SendHttpGif");
        assert_eq!(body["LcdArray"], json!([0, 0, 0, 1, 0]));
        assert_eq!(body["PicNum"], 1);
        assert_eq!(body["PicOffset"], 0);
        assert_eq!(body["PicWidth"], 128);
        assert!(body["PicID"].as_u64().unwrap() >= 1000);

        let jpeg = general_purpose::STANDARD
            .decode(body["PicData"].as_str().unwrap())
            .unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (128, 128));
    }

    #[tokio::test]
    async fn upload_image_from_url_downloads_then_sends() {
        let server = ok_device().await;
        let png = write_test_png("url", 16, 16);
        Mock::given(method("GET"))
            .and(path("/img.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(std::fs::read(&png).unwrap()))
            .mount(&server)
            .await;
        let _ = std::fs::remove_file(&png);

        upload_image_from_url(host(&server), 0, format!("{}/img.png", server.uri()))
            .await
            .unwrap();

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["LcdArray"], json!([1, 0, 0, 0, 0]));
    }

    #[tokio::test]
    async fn upload_image_from_missing_file_fails_without_request() {
        let server = ok_device().await;
        let err = upload_image_from_file(host(&server), 0, "Z:/no/such/file.png".into())
            .await
            .unwrap_err();
        assert!(err.contains("Failed to open image file"), "{err}");
        assert!(sent_bodies(&server).await.is_empty());
    }

    #[tokio::test]
    async fn upload_image_data_sends_composed_screen() {
        let server = ok_device().await;
        let data_url = format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(png_bytes(200, 100, [255, 0, 0]))
        );

        upload_image_data(host(&server), 4, data_url).await.unwrap();

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["Command"], "Draw/SendHttpGif");
        assert_eq!(bodies[0]["LcdArray"], json!([0, 0, 0, 0, 1]));
        let jpeg = general_purpose::STANDARD
            .decode(bodies[0]["PicData"].as_str().unwrap())
            .unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (128, 128));
        let px = decoded.get_pixel(64, 64);
        assert!(px[0] > 200 && px[1] < 60 && px[2] < 60, "still red: {px:?}");
    }

    #[tokio::test]
    async fn upload_image_data_accepts_plain_base64() {
        let server = ok_device().await;
        let b64 = general_purpose::STANDARD.encode(png_bytes(8, 8, [0, 0, 255]));
        upload_image_data(host(&server), 0, b64).await.unwrap();
        assert_eq!(sent_bodies(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn upload_image_data_rejects_bad_data_without_request() {
        let server = ok_device().await;
        let err = upload_image_data(host(&server), 0, "not base64!".into())
            .await
            .unwrap_err();
        assert!(err.contains("Invalid image data"), "{err}");
        let err = upload_image_data(host(&server), 0, general_purpose::STANDARD.encode("text"))
            .await
            .unwrap_err();
        assert!(err.contains("Failed to decode image"), "{err}");
        assert!(sent_bodies(&server).await.is_empty());
    }

    #[tokio::test]
    async fn fetch_image_base64_returns_data_url() {
        let server = MockServer::start().await;
        let png = png_bytes(4, 4, [0, 255, 0]);
        Mock::given(method("GET"))
            .and(path("/pic"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png.clone()))
            .mount(&server)
            .await;

        let url = fetch_image_base64(format!("{}/pic", server.uri())).await.unwrap();
        let b64 = url.strip_prefix("data:image/png;base64,").expect(&url);
        assert_eq!(general_purpose::STANDARD.decode(b64).unwrap(), png);
    }

    #[tokio::test]
    async fn fetch_image_base64_rejects_non_images() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
            .mount(&server)
            .await;
        assert!(fetch_image_base64(server.uri()).await.is_err());
    }

    fn png_bytes(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageOutputFormat::Png).unwrap();
        out.into_inner()
    }

    #[tokio::test]
    async fn select_lcd_clock_sends_the_given_dial() {
        let server = ok_device().await;
        select_lcd_clock(host(&server), 300038420, 978, 2, 12).await.unwrap();

        let body = &sent_bodies(&server).await[0];
        assert_eq!(body["Command"], "Channel/SetClockSelectId");
        assert_eq!(body["ClockId"], 12);
        assert_eq!(body["LcdIndex"], 2);
    }

    #[tokio::test]
    async fn activate_pc_monitor_selects_clock_625() {
        let server = ok_device().await;
        activate_pc_monitor(host(&server), 300038420, 978, 4)
            .await
            .unwrap();

        let body = &sent_bodies(&server).await[0];
        assert_eq!(body["Command"], "Channel/SetClockSelectId");
        assert_eq!(body["ClockId"], 625);
        assert_eq!(body["LcdIndex"], 4);
        assert_eq!(body["LcdIndependence"], 978);
    }

    #[tokio::test]
    async fn send_pc_metrics_sends_update_pc_para_info() {
        let server = ok_device().await;
        send_pc_metrics(host(&server), 2, vec!["CPU 10%".into(), "GPU 20%".into()])
            .await
            .unwrap();

        assert_eq!(
            sent_bodies(&server).await[0],
            json!({
                "Command": "Device/UpdatePCParaInfo",
                "ScreenList": [{ "LcdId": 2, "DispData": ["CPU 10%", "GPU 20%"] }]
            })
        );
    }

    #[tokio::test]
    async fn device_commands_surface_error_code() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 1 })))
            .mount(&server)
            .await;

        assert!(send_pc_metrics(host(&server), 0, vec![]).await.is_err());
        assert!(activate_pc_monitor(host(&server), 1, 1, 0).await.is_err());
    }

    #[tokio::test]
    async fn draw_commands_succeed_on_token_error() {
        // Verified on a Times Gate: images are drawn even when it replies this.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "error_code": "DeviceToken is err" })),
            )
            .mount(&server)
            .await;

        assert!(send_pc_metrics(host(&server), 0, vec![]).await.is_ok());
        assert!(activate_pc_monitor(host(&server), 1, 1, 0).await.is_ok());
    }

    #[tokio::test]
    async fn get_lcd_info_resolves_device_id_by_ip() {
        let cloud = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Device/ReturnSameLANDevice"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "DeviceList": [
                    { "DeviceName": "Other", "DeviceId": 1, "DevicePrivateIP": "10.0.0.2" },
                    { "DeviceName": "Gate", "DeviceId": 300038420, "DevicePrivateIP": "10.0.0.100", "Hardware": 400 }
                ]
            })))
            .mount(&cloud)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/Get5LcdInfoV2"))
            .and(body_json(json!({ "DeviceId": 300038420, "DeviceType": "LCD" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ChannelType": 1,
                "LcdIndependence": 980,
                "LcdIndependenceList": [
                    { "LcdIndependence": 978, "LcdList": [] },
                    { "LcdIndependence": 980, "LcdList": [{ "LcdClockId": 625 }] }
                ]
            })))
            .expect(1)
            .mount(&cloud)
            .await;

        let info = get_lcd_info_from(&cloud.uri(), "10.0.0.100").await.unwrap();
        assert_eq!(info.device_id, 300038420);
        assert_eq!(info.lcd_independence, 980);
        assert_eq!(info.independence_list.len(), 2);
    }

    #[tokio::test]
    async fn get_lcd_info_fails_for_unknown_ip() {
        let cloud = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Device/ReturnSameLANDevice"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0, "DeviceList": []
            })))
            .mount(&cloud)
            .await;

        let err = get_lcd_info_from(&cloud.uri(), "10.0.0.100")
            .await
            .unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }

    fn make_test_gif(colors: &[[u8; 4]], delay_ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut out);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            let frames = colors.iter().map(|&c| {
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(16, 16, image::Rgba(c)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(delay_ms, 1),
                )
            });
            enc.encode_frames(frames).unwrap();
        }
        out
    }

    #[tokio::test]
    async fn upload_animated_image_sends_all_frames_with_same_pic_id_and_overlay() {
        let server = ok_device().await;
        let gif = make_test_gif(
            &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]],
            90,
        );
        let gif_url = format!(
            "data:image/gif;base64,{}",
            general_purpose::STANDARD.encode(&gif)
        );
        // Transparent overlay with a white square at (0..16, 0..16).
        let mut ov = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        for y in 0..16 {
            for x in 0..16 {
                ov.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let mut ov_png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(ov)
            .write_to(&mut ov_png, image::ImageOutputFormat::Png)
            .unwrap();
        let ov_url = format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(ov_png.into_inner())
        );

        let res = upload_animated_image(host(&server), 2, gif_url, Some(ov_url))
            .await
            .unwrap();
        assert_eq!(
            res,
            AnimatedUploadResult { total_frames: 3, sent_frames: 3, truncated: false }
        );

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 3);
        let pic_id = bodies[0]["PicID"].as_u64().unwrap();
        for (i, body) in bodies.iter().enumerate() {
            assert_eq!(body["Command"], "Draw/SendHttpGif");
            assert_eq!(body["LcdArray"], json!([0, 0, 1, 0, 0]));
            assert_eq!(body["PicNum"], 3);
            assert_eq!(body["PicOffset"], i);
            assert_eq!(body["PicID"], pic_id);
            assert_eq!(body["PicSpeed"], 90);
            assert_eq!(body["PicWidth"], 128);
            let jpeg = general_purpose::STANDARD
                .decode(body["PicData"].as_str().unwrap())
                .unwrap();
            let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
            assert_eq!(decoded.dimensions(), (128, 128));
            // Overlay white square at (8, 8) is present on every frame.
            let ov_px = decoded.get_pixel(8, 8);
            assert!(ov_px[0] > 200 && ov_px[1] > 200 && ov_px[2] > 200, "overlay white: {ov_px:?}");
        }
    }

    #[tokio::test]
    async fn upload_animated_image_truncates_beyond_max_frames() {
        let server = ok_device().await;
        let colors = vec![[0, 128, 255, 255]; gif_frames::MAX_GIF_FRAMES + 5];
        let gif = make_test_gif(&colors, 60);
        let gif_url = format!(
            "data:image/gif;base64,{}",
            general_purpose::STANDARD.encode(&gif)
        );

        let res = upload_animated_image(host(&server), 0, gif_url, None)
            .await
            .unwrap();
        assert_eq!(
            res,
            AnimatedUploadResult {
                total_frames: gif_frames::MAX_GIF_FRAMES + 5,
                sent_frames: gif_frames::MAX_GIF_FRAMES,
                truncated: true,
            }
        );
        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), gif_frames::MAX_GIF_FRAMES);
        assert_eq!(bodies[0]["PicNum"], gif_frames::MAX_GIF_FRAMES);
        assert_eq!(bodies.last().unwrap()["PicOffset"], gif_frames::MAX_GIF_FRAMES - 1);
    }

    #[test]
    fn fit_image_to_canvas_handles_cover_contain_stretch_and_alpha() {
        // Wide 200×100 image: red left half, blue right half, transparent top strip.
        let mut src = image::RgbaImage::from_pixel(200, 100, image::Rgba([0, 0, 255, 255]));
        for y in 0..100 {
            for x in 0..100 {
                src.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        for y in 0..10 {
            for x in 0..200 {
                src.put_pixel(x, y, image::Rgba([0, 255, 0, 0]));
            }
        }
        let img = DynamicImage::ImageRgba8(src);

        let cover = fit_image_to_canvas(&img, 128, ImageFit::Cover);
        assert_eq!(cover.dimensions(), (128, 128));
        // Transparent top row flattens onto black.
        assert_eq!(*cover.get_pixel(64, 2), image::Rgba([0, 0, 0, 255]));
        // Left side of cropped center is red, right side is blue.
        assert_eq!(*cover.get_pixel(10, 64), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*cover.get_pixel(118, 64), image::Rgba([0, 0, 255, 255]));

        let contain = fit_image_to_canvas(&img, 128, ImageFit::Contain);
        assert_eq!(contain.dimensions(), (128, 128));
        // Letterbox bars at top and bottom are opaque black.
        assert_eq!(*contain.get_pixel(64, 5), image::Rgba([0, 0, 0, 255]));
        assert_eq!(*contain.get_pixel(64, 122), image::Rgba([0, 0, 0, 255]));
        // Middle row holds the scaled image.
        assert_eq!(*contain.get_pixel(20, 64), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*contain.get_pixel(108, 64), image::Rgba([0, 0, 255, 255]));

        let stretch = fit_image_to_canvas(&img, 128, ImageFit::Stretch);
        assert_eq!(stretch.dimensions(), (128, 128));
        assert_eq!(*stretch.get_pixel(64, 2), image::Rgba([0, 0, 0, 255]));
        assert_eq!(*stretch.get_pixel(10, 120), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*stretch.get_pixel(118, 120), image::Rgba([0, 0, 255, 255]));
    }

    #[tokio::test]
    async fn send_image_bytes_handles_static_png_and_animated_gif() {
        let server = ok_device().await;
        let png = png_bytes(160, 80, [10, 200, 30]);
        let static_res = send_image_bytes(&host(&server), 1, png, ImageFit::Contain)
            .await
            .unwrap();
        assert_eq!(static_res, None);

        let gif = make_test_gif(&[[255, 0, 0, 255], [0, 0, 255, 255]], 100);
        let anim_res = send_image_bytes(&host(&server), 2, gif, ImageFit::Cover)
            .await
            .unwrap();
        assert_eq!(
            anim_res,
            Some(AnimatedUploadResult { total_frames: 2, sent_frames: 2, truncated: false })
        );

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 3);
        assert_eq!(bodies[0]["LcdArray"], json!([0, 1, 0, 0, 0]));
        assert_eq!(bodies[0]["PicNum"], 1);
        assert_eq!(bodies[1]["LcdArray"], json!([0, 0, 1, 0, 0]));
        assert_eq!(bodies[1]["PicNum"], 2);
        assert_eq!(bodies[2]["PicNum"], 2);
    }

    /// Manual check on a real Times Gate: sends a 6-frame animated GIF with a
    /// static overlay to LCD 0 (or `DIVOOM_TEST_SCREEN`).
    ///
    /// DIVOOM_TEST_IP=192.168.1.147 cargo test animated_gif_on_device -- --ignored --nocapture
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn animated_gif_on_device() {
        dotenvy::dotenv().ok();
        let ip = std::env::var("DIVOOM_TEST_IP").expect("set DIVOOM_TEST_IP");
        let screen: u32 = std::env::var("DIVOOM_TEST_SCREEN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let token = std::env::var("DIVOOM_LOCAL_TOKEN").ok().and_then(|t| t.trim().parse().ok());
        crate::divoom_api::set_local_token(&ip, token);

        // 8-frame sweeping color bar animation so motion is obvious on the LCD.
        let palette = [
            [220, 40, 60, 255],
            [240, 140, 20, 255],
            [230, 220, 30, 255],
            [40, 200, 90, 255],
            [30, 180, 230, 255],
            [80, 100, 250, 255],
            [180, 60, 240, 255],
            [240, 60, 160, 255],
        ];
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            let frames = palette.iter().enumerate().map(|(i, &c)| {
                let mut img = image::RgbaImage::from_pixel(128, 128, image::Rgba([12, 14, 24, 255]));
                let x0 = (i as u32) * 16;
                for y in 24..104 {
                    for x in x0..(x0 + 32).min(128) {
                        img.put_pixel(x, y, image::Rgba(c));
                    }
                }
                image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(120, 1))
            });
            enc.encode_frames(frames).unwrap();
        }

        // Static white border/bar overlay.
        let mut ov = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        for y in 8..16 {
            for x in 16..112 {
                ov.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let mut ov_png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(ov)
            .write_to(&mut ov_png, image::ImageOutputFormat::Png)
            .unwrap();

        let gif_url = format!("data:image/gif;base64,{}", general_purpose::STANDARD.encode(&gif));
        let ov_url = format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(ov_png.into_inner())
        );

        let res = upload_animated_image(ip, screen, gif_url, Some(ov_url))
            .await
            .unwrap();
        println!("animated_gif_on_device ok: {:?}", res);
    }

    #[tokio::test]
    async fn send_pixoo_image_bytes_sends_rgb888_without_lcd_array() {
        let server = ok_device().await;
        let png = png_bytes(100, 50, [10, 20, 240]);
        let res = send_pixoo_image_bytes(&host(&server), 64, png, ImageFit::Cover, None)
            .await
            .unwrap();
        assert!(res.is_none());

        let bodies = sent_bodies(&server).await;
        assert_eq!(bodies.len(), 1);
        let body = &bodies[0];
        assert_eq!(body["Command"], "Draw/SendHttpGif");
        assert!(body.get("LcdArray").is_none());
        assert_eq!(body["PicWidth"], 64);
        assert_eq!(body["PicNum"], 1);
        assert_eq!(body["PicOffset"], 0);
        let rgb = general_purpose::STANDARD
            .decode(body["PicData"].as_str().unwrap())
            .unwrap();
        assert_eq!(rgb.len(), 64 * 64 * 3);
    }
}
