//! Animated GIF decoding, cover-cropping, text overlay compositing, and encoding.
//!
//! Used both by `draw_commands::upload_animated_image` (multi-frame
//! `Draw/SendHttpGif`) and by `live_screen::send_live_screen` (animated
//! `BackgroudGif` under live type-23 texts).

use std::io::Cursor;

use base64::{engine::general_purpose, Engine as _};
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{crop_imm, overlay as composite_overlay, resize, FilterType};
use image::{AnimationDecoder, ColorType, Delay, DynamicImage, Frame, ImageEncoder, ImageFormat, Rgba, RgbaImage};

/// Maximum number of frames sent to a Times Gate (`Draw/SendHttpGif` firmware limit).
pub const MAX_GIF_FRAMES: usize = 60;

/// Default delay (ms) used when a GIF frame has a 0 or <20 ms delay, matching browsers.
const DEFAULT_FRAME_DELAY_MS: u32 = 100;
const MIN_FRAME_DELAY_MS: u32 = 20;
const MAX_FRAME_DELAY_MS: u32 = 10_000;

pub struct AnimationFrame {
    pub rgba: RgbaImage,
    pub delay_ms: u32,
}

pub struct DecodedAnimation {
    pub frames: Vec<AnimationFrame>,
    pub total_frames: usize,
    pub truncated: bool,
}

impl DecodedAnimation {
    /// Mean frame delay in milliseconds, clamped to `[MIN_FRAME_DELAY_MS, MAX_FRAME_DELAY_MS]`.
    pub fn average_delay_ms(&self) -> u32 {
        if self.frames.is_empty() {
            return DEFAULT_FRAME_DELAY_MS;
        }
        let sum: u64 = self.frames.iter().map(|f| f.delay_ms as u64).sum();
        let avg = (sum as f64 / self.frames.len() as f64).round() as u32;
        avg.clamp(MIN_FRAME_DELAY_MS, MAX_FRAME_DELAY_MS)
    }
}

/// Strips an optional `data:<mime>;base64,` prefix and decodes base64 bytes.
pub fn decode_base64_bytes(data: &str) -> Result<Vec<u8>, String> {
    let b64 = data.split_once(";base64,").map_or(data, |(_, b64)| b64);
    general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("Invalid image data: {}", e))
}

pub fn is_gif(bytes: &[u8]) -> bool {
    image::guess_format(bytes).ok() == Some(ImageFormat::Gif)
}

/// True if `bytes` is already a valid `size × size` animated GIF within `MAX_GIF_FRAMES`,
/// so it can be served as-is without re-quantizing when there is no text overlay.
pub fn is_ready_animated_gif(bytes: &[u8], size: u32) -> bool {
    if bytes.len() < 10 || !is_gif(bytes) {
        return false;
    }
    let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
    let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
    if width != size || height != size {
        return false;
    }
    let Ok(decoder) = GifDecoder::new(Cursor::new(bytes)) else {
        return false;
    };
    let mut count = 0usize;
    for frame in decoder.into_frames() {
        if frame.is_err() {
            return false;
        }
        count += 1;
        if count > MAX_GIF_FRAMES {
            return false;
        }
    }
    count > 1
}

/// Decodes an optional base64 transparent PNG text overlay and resizes it to `size × size`.
pub fn decode_overlay(data: Option<&str>, size: u32) -> Result<Option<RgbaImage>, String> {
    let Some(data) = data.filter(|s| !s.trim().is_empty()) else {
        return Ok(None);
    };
    let bytes = decode_base64_bytes(data)?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Failed to decode text overlay: {}", e))?
        .to_rgba8();
    let img = if img.dimensions() == (size, size) {
        img
    } else {
        resize(&img, size, size, FilterType::Triangle)
    };
    Ok(Some(img))
}

fn normalize_delay(delay: Delay) -> u32 {
    let (numer, denom) = delay.numer_denom_ms();
    if denom == 0 {
        return DEFAULT_FRAME_DELAY_MS;
    }
    let ms = (numer as f64 / denom as f64).round() as u32;
    if ms < MIN_FRAME_DELAY_MS {
        DEFAULT_FRAME_DELAY_MS
    } else {
        ms.min(MAX_FRAME_DELAY_MS)
    }
}

/// Scales like CSS `object-fit: cover` onto an opaque black `size × size` canvas,
/// then composites `text_overlay` (if any) on top.
fn prepare_frame(src: &RgbaImage, text_overlay: Option<&RgbaImage>, size: u32) -> RgbaImage {
    let (w, h) = src.dimensions();
    let mut canvas = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 255]));
    if w > 0 && h > 0 {
        let scale = (size as f64 / w as f64).max(size as f64 / h as f64);
        let new_w = ((w as f64 * scale).round() as u32).max(size);
        let new_h = ((h as f64 * scale).round() as u32).max(size);
        let resized = if (new_w, new_h) == (w, h) {
            src.clone()
        } else {
            resize(src, new_w, new_h, FilterType::Triangle)
        };
        let crop_x = (new_w - size) / 2;
        let crop_y = (new_h - size) / 2;
        let cropped = crop_imm(&resized, crop_x, crop_y, size, size).to_image();
        composite_overlay(&mut canvas, &cropped, 0, 0);
    }
    if let Some(ov) = text_overlay {
        composite_overlay(&mut canvas, ov, 0, 0);
    }
    canvas
}

/// Decodes a static image (PNG, JPEG, WebP, BMP, single-frame GIF) and
/// cover-crops it onto an opaque black `size × size` canvas.
pub fn prepare_static_image(bytes: &[u8], size: u32) -> Result<RgbaImage, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Failed to decode image: {}", e))?
        .to_rgba8();
    Ok(prepare_frame(&img, None, size))
}

/// Decodes a GIF's frames (capped at `MAX_GIF_FRAMES`), cover-crops each to
/// `size × size` on black, and composites `text_overlay` over every frame.
pub fn decode_gif_frames(
    bytes: &[u8],
    text_overlay: Option<&RgbaImage>,
    size: u32,
) -> Result<DecodedAnimation, String> {
    let decoder = GifDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("Failed to decode GIF: {}", e))?;

    let mut frames = Vec::new();
    let mut total_frames = 0usize;
    for frame_res in decoder.into_frames() {
        let frame = frame_res.map_err(|e| format!("Failed to decode GIF frame: {}", e))?;
        total_frames += 1;
        if frames.len() < MAX_GIF_FRAMES {
            let delay_ms = normalize_delay(frame.delay());
            let rgba = prepare_frame(&frame.into_buffer(), text_overlay, size);
            frames.push(AnimationFrame { rgba, delay_ms });
        }
    }

    if frames.is_empty() {
        return Err("GIF contains no frames".to_string());
    }

    Ok(DecodedAnimation {
        truncated: total_frames > MAX_GIF_FRAMES,
        total_frames,
        frames,
    })
}

/// Encodes an opaque `RgbaImage` as an RGB JPEG (for `Draw/SendHttpGif`).
pub fn encode_frame_jpeg(rgba: &RgbaImage) -> Result<Vec<u8>, String> {
    let rgb = DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
    let mut buffer = Vec::new();
    JpegEncoder::new(&mut buffer)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8)
        .map_err(|e| format!("Failed to encode frame JPEG: {}", e))?;
    Ok(buffer)
}

/// Encodes prepared frames as a looping animated GIF (`Repeat::Infinite`).
/// Speed 10 trades a little palette quality for ~5× faster encoding.
pub fn encode_animated_gif(frames: &[AnimationFrame]) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut buffer, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| format!("Failed to encode GIF: {}", e))?;
        let gif_frames = frames.iter().map(|f| {
            Frame::from_parts(
                f.rgba.clone(),
                0,
                0,
                Delay::from_numer_denom_ms(f.delay_ms, 1),
            )
        });
        encoder
            .encode_frames(gif_frames)
            .map_err(|e| format!("Failed to encode GIF frames: {}", e))?;
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_gif(w: u32, h: u32, colors: &[[u8; 4]], delay_ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            enc.set_repeat(Repeat::Infinite).unwrap();
            let frames = colors.iter().map(|&c| {
                Frame::from_parts(
                    RgbaImage::from_pixel(w, h, Rgba(c)),
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay_ms, 1),
                )
            });
            enc.encode_frames(frames).unwrap();
        }
        out
    }

    #[test]
    fn decodes_animated_gif_with_delays_and_overlay() {
        let gif = make_gif(
            64,
            32,
            &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]],
            80,
        );
        // White pixel at (10, 10), transparent elsewhere.
        let mut ov = RgbaImage::from_pixel(128, 128, Rgba([0, 0, 0, 0]));
        ov.put_pixel(10, 10, Rgba([255, 255, 255, 255]));

        let anim = decode_gif_frames(&gif, Some(&ov), 128).unwrap();
        assert_eq!(anim.total_frames, 3);
        assert_eq!(anim.frames.len(), 3);
        assert!(!anim.truncated);
        assert_eq!(anim.average_delay_ms(), 80);

        for frame in &anim.frames {
            assert_eq!(frame.rgba.dimensions(), (128, 128));
            assert_eq!(frame.rgba.get_pixel(10, 10), &Rgba([255, 255, 255, 255]));
        }
        assert_eq!(anim.frames[0].rgba.get_pixel(64, 64), &Rgba([255, 0, 0, 255]));
        assert_eq!(anim.frames[1].rgba.get_pixel(64, 64), &Rgba([0, 255, 0, 255]));
        assert_eq!(anim.frames[2].rgba.get_pixel(64, 64), &Rgba([0, 0, 255, 255]));
    }

    #[test]
    fn caps_frames_at_max_and_marks_truncated() {
        let colors = vec![[10, 20, 30, 255]; MAX_GIF_FRAMES + 15];
        let gif = make_gif(16, 16, &colors, 50);

        let anim = decode_gif_frames(&gif, None, 128).unwrap();
        assert_eq!(anim.total_frames, MAX_GIF_FRAMES + 15);
        assert_eq!(anim.frames.len(), MAX_GIF_FRAMES);
        assert!(anim.truncated);
    }

    #[test]
    fn zero_delay_defaults_to_100ms() {
        let gif = make_gif(8, 8, &[[255, 0, 0, 255], [0, 0, 255, 255]], 0);
        let anim = decode_gif_frames(&gif, None, 128).unwrap();
        assert_eq!(anim.average_delay_ms(), 100);
    }

    #[test]
    fn transparent_gif_pixels_flatten_to_black() {
        let gif = make_gif(8, 8, &[[255, 255, 255, 0], [0, 255, 0, 255]], 100);
        let anim = decode_gif_frames(&gif, None, 128).unwrap();
        assert_eq!(anim.frames[0].rgba.get_pixel(64, 64), &Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn encode_animated_gif_roundtrips_frames() {
        let gif = make_gif(16, 16, &[[255, 0, 0, 255], [0, 0, 255, 255]], 120);
        let anim = decode_gif_frames(&gif, None, 128).unwrap();
        let encoded = encode_animated_gif(&anim.frames).unwrap();
        assert_eq!(&encoded[..6], b"GIF89a");
        assert!(is_ready_animated_gif(&encoded, 128));
        assert!(!is_ready_animated_gif(&gif, 128)); // 16x16 != 128x128
        let single = make_gif(128, 128, &[[255, 0, 0, 255]], 100);
        assert!(!is_ready_animated_gif(&single, 128)); // only 1 frame
        let redecoded = decode_gif_frames(&encoded, None, 128).unwrap();
        assert_eq!(redecoded.frames.len(), 2);
        assert_eq!(redecoded.frames[0].rgba.dimensions(), (128, 128));
    }
}
