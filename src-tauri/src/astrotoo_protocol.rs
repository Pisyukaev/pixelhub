//! Pure protocol builders, parsers, multipart wire serializer, and baseline
//! YCbCr 4:2:0 JPEG encoder/inspector for Divoom **AstroToo** (Hardware 530,
//! 480×480 display, LAN HTTP API on port 9000).

use std::io::Cursor;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use image::codecs::gif::GifDecoder;
use image::imageops::{crop_imm, overlay as composite_overlay, resize, FilterType};
use image::{AnimationDecoder, DynamicImage, ImageOutputFormat, Rgba, RgbaImage};
use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder, SamplingFactor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const ASTROTOO_HTTP_PORT: u16 = 9000;
pub const ASTROTOO_CANVAS_SIZE: u32 = 480;
pub const ASTROTOO_JPEG_MAX_BYTES: usize = 500 * 1024;
pub const ASTROTOO_DIVM_TARGET_BYTES: usize = 500 * 1024;
pub const ASTROTOO_DIVM_HARD_CAP_BYTES: usize = 1_500_000;
pub const ASTROTOO_SLOT_MAX_PASSTHROUGH_BYTES: usize = 2 * 1024 * 1024;
pub const ASTROTOO_DIVM_MAX_FRAMES: usize = 60;
pub const ASTROTOO_DIVM_MIN_FRAMES: usize = 8;
pub const CLOUD_CHINA_REVIEW_BASE: &str = "https://appchina.divoom-gz.com";

pub const BOUNDARY_CREATE: &str = "----DivoomMcpCreateClockBoundary7YA4YWxkTrZu0gW";
pub const BOUNDARY_PATCH: &str = "----DivoomMcpPatchClockBoundary7YA4YWxkTrZu0gW";
pub const BOUNDARY_ASSET: &str = "----DivoomMcpUploadAssetBoundary7YA4YWxkTrZu0gW";

static PACKET_FLAG_COUNTER: AtomicU32 = AtomicU32::new(1);

fn next_packet_flag() -> u32 {
    loop {
        let current = PACKET_FLAG_COUNTER.load(Ordering::Relaxed);
        let next = if current >= i32::MAX as u32 - 1 || current == 0 {
            1
        } else {
            current + 1
        };
        if PACKET_FLAG_COUNTER
            .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return current.max(1);
        }
    }
}

/// Builds an HTTP URL for an AstroToo device endpoint.
/// Appends `:9000` when `ip` does not already include a port (allowing
/// wiremock `127.0.0.1:<port>` targets in tests).
pub fn astrotoo_url(ip: &str, path: &str) -> String {
    let trimmed_ip = ip.trim().trim_end_matches('/');
    let norm_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{}", path)
    };
    if trimmed_ip.contains(':') {
        format!("http://{}{}", trimmed_ip, norm_path)
    } else {
        format!("http://{}:{}{}", trimmed_ip, ASTROTOO_HTTP_PORT, norm_path)
    }
}

/// Builds the standard AstroToo LAN/cloud JSON envelope matching firmware
/// `divoom_net_command_json_packet`.
pub fn build_envelope(command: &str, device_id: Option<u64>, extra: Value) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("Command".to_string(), Value::String(command.to_string()));
    obj.insert("ReturnCode".to_string(), json!(0));
    obj.insert("ReturnMessage".to_string(), Value::String(String::new()));
    obj.insert("DeviceType".to_string(), Value::String("AstroToo".to_string()));
    obj.insert("DeviceId".to_string(), json!(device_id.unwrap_or(0)));
    obj.insert("PacketFlag".to_string(), json!(next_packet_flag()));

    if let Value::Object(map) = extra {
        for (k, v) in map {
            obj.insert(k, v);
        }
    }

    Value::Object(obj)
}

/// Validates an AstroToo JSON response. Requires a `ReturnCode` field and
/// fails when it is non-zero.
pub fn check_astrotoo_response(response: Value) -> Result<Value, String> {
    let Some(code_val) = response.get("ReturnCode") else {
        return Err("Invalid AstroToo response: missing ReturnCode".to_string());
    };
    let code = code_val
        .as_i64()
        .or_else(|| code_val.as_str().and_then(|s| s.trim().parse::<i64>().ok()));
    match code {
        Some(0) => Ok(response),
        Some(c) => {
            let msg = response
                .get("ReturnMessage")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            match msg {
                Some(m) => Err(m.to_string()),
                None => Err(format!("AstroToo returned ReturnCode {}", c)),
            }
        }
        None => Err("Invalid AstroToo response: non-numeric ReturnCode".to_string()),
    }
}

// ---------------------------------------------------------------------------
// Data models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooCapabilities {
    pub supports_clock_share: bool,
    pub supports_separate_clock_previews: bool,
}

fn default_font() -> u32 {
    6
}
fn default_size() -> u32 {
    64
}
fn default_w() -> u32 {
    200
}
fn default_h() -> u32 {
    80
}
fn default_alig() -> u32 {
    3
}
fn default_transp() -> u32 {
    100
}
fn default_color_1() -> String {
    "#ffffff".to_string()
}
fn default_color_2() -> String {
    "#000000".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooClockItem {
    #[serde(default)]
    pub item_id: String,
    #[serde(default)]
    pub disp: u32,
    #[serde(default = "default_font")]
    pub font: u32,
    #[serde(default = "default_size")]
    pub size: u32,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default = "default_w")]
    pub w: u32,
    #[serde(default = "default_h")]
    pub h: u32,
    /// Alignment: `4` = left, `3` = center, `5` = right.
    #[serde(default = "default_alig")]
    pub alig: u32,
    #[serde(default)]
    pub sep: i32,
    #[serde(default)]
    pub angle: i32,
    #[serde(default)]
    pub hier: i32,
    #[serde(default = "default_transp")]
    pub transp: u32,
    #[serde(default)]
    pub animation: u32,
    #[serde(default)]
    pub image_id: u32,
    #[serde(default)]
    pub image_addr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_image: Option<String>,
    #[serde(default = "default_color_1")]
    pub color_1: String,
    #[serde(default = "default_color_2")]
    pub color_2: String,
    #[serde(default)]
    pub info: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooClockInfo {
    pub clock_id: u64,
    pub clock_name: String,
    pub name_cn: String,
    pub name_en: String,
    pub items: Vec<AstroTooClockItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooFont {
    pub id: u64,
    pub font_type: u8,
    pub name: String,
    pub available_locally: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooDeviceClock {
    pub clock_id: u64,
    pub status: Option<i64>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooShareResult {
    pub shared: bool,
    pub clock_id: u64,
    pub status: Option<i64>,
    pub classify_id: Option<u64>,
    pub message_info: String,
    pub uploaded_files: u64,
    pub reused_files: u64,
    pub deleted_files: u64,
}

// ---------------------------------------------------------------------------
// Parsers & helpers
// ---------------------------------------------------------------------------

pub(crate) fn value_to_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

pub(crate) fn value_to_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}

pub(crate) fn value_to_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        _ => false,
    }
}

pub fn parse_brightness(json: &Value) -> Option<u8> {
    json.get("Brightness")
        .and_then(value_to_u64)
        .map(|v| v.min(100) as u8)
}

pub fn parse_capabilities(json: &Value) -> AstroTooCapabilities {
    AstroTooCapabilities {
        supports_clock_share: json
            .get("SupportsClockShare")
            .map(value_to_bool)
            .unwrap_or(false),
        supports_separate_clock_previews: json
            .get("SupportsSeparateClockPreviews")
            .map(value_to_bool)
            .unwrap_or(false),
    }
}

pub fn extract_clock_id(data: &Value) -> Option<u64> {
    let candidates = [
        data.get("ClockId"),
        data.get("clockId"),
        data.get("ClockID"),
        data.pointer("/ReturnData/ClockId"),
        data.pointer("/ReturnData/clockId"),
        data.pointer("/ReturnData/DeviceClock/ClockId"),
        data.pointer("/DeviceClock/ClockId"),
        data.pointer("/data/ClockId"),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(id) = value_to_u64(c) {
            if id > 0 {
                return Some(id);
            }
        }
    }
    None
}

pub fn parse_clock_info(json: &Value) -> AstroTooClockInfo {
    let clock_obj = json
        .pointer("/ReturnData/DeviceClock")
        .or_else(|| json.get("DeviceClock"))
        .unwrap_or(json);

    let clock_id = extract_clock_id(json).unwrap_or(0);
    let get_str = |obj: &Value, key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    let clock_name = {
        let s = get_str(clock_obj, "ClockName");
        if !s.is_empty() {
            s
        } else {
            get_str(json, "ClockName")
        }
    };
    let name_cn = {
        let s = get_str(clock_obj, "NameCn");
        if !s.is_empty() {
            s
        } else {
            get_str(json, "NameCn")
        }
    };
    let name_en = {
        let s = get_str(clock_obj, "NameEn");
        if !s.is_empty() {
            s
        } else {
            get_str(json, "NameEn")
        }
    };

    let items_val = json
        .get("ItemList")
        .and_then(Value::as_array)
        .or_else(|| json.pointer("/ReturnData/DeviceClock/ItemList").and_then(Value::as_array))
        .or_else(|| json.pointer("/ReturnData/ItemList").and_then(Value::as_array));

    let items = items_val
        .map(|arr| {
            arr.iter()
                .filter_map(|v| serde_json::from_value::<AstroTooClockItem>(v.clone()).ok())
                .collect()
        })
        .unwrap_or_default();

    AstroTooClockInfo {
        clock_id,
        clock_name,
        name_cn,
        name_en,
        items,
    }
}

pub fn parse_font_list(json: &Value) -> Vec<AstroTooFont> {
    let Some(list) = json.get("FontList").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|row| {
            let id = row
                .get("id")
                .or_else(|| row.get("ID"))
                .and_then(value_to_u64)
                .filter(|&id| id > 0)?;
            let font_type = row
                .get("type")
                .or_else(|| row.get("Type"))
                .and_then(value_to_u64)
                .unwrap_or(1) as u8;
            let name = row
                .get("name")
                .or_else(|| row.get("Name"))
                .or_else(|| row.get("NameEn"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let available_locally = row
                .get("AvailableLocally")
                .or_else(|| row.get("availableLocally"))
                .map(value_to_bool)
                .unwrap_or(false);
            Some(AstroTooFont {
                id,
                font_type,
                name,
                available_locally,
            })
        })
        .collect()
}

pub fn parse_device_clock_list(json: &Value) -> Vec<AstroTooDeviceClock> {
    let Some(list) = json.get("ClockList").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|row| {
            let clock_id = row
                .get("ClockId")
                .or_else(|| row.get("clockId"))
                .and_then(value_to_u64)
                .filter(|&id| id > 0)?;
            let status = row.get("Status").and_then(value_to_i64);
            let name = ["ClockName", "NameEn", "NameCn"]
                .iter()
                .find_map(|k| {
                    row.get(*k)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_default();
            Some(AstroTooDeviceClock {
                clock_id,
                status,
                name,
            })
        })
        .collect()
}

pub fn parse_share_result(json: &Value, fallback_clock_id: u64) -> AstroTooShareResult {
    AstroTooShareResult {
        shared: json.get("Shared").map(value_to_bool).unwrap_or(false),
        clock_id: extract_clock_id(json).unwrap_or(fallback_clock_id),
        status: json.get("Status").and_then(value_to_i64),
        classify_id: json
            .get("ClassifyId")
            .and_then(value_to_u64)
            .filter(|&id| id > 0),
        message_info: json
            .get("MessageInfo")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        uploaded_files: json
            .get("UploadedFiles")
            .and_then(value_to_u64)
            .unwrap_or(0),
        reused_files: json
            .get("ReusedFiles")
            .and_then(value_to_u64)
            .unwrap_or(0),
        deleted_files: json
            .get("DeletedFiles")
            .and_then(value_to_u64)
            .unwrap_or(0),
    }
}

/// Ensures every item has a non-empty `item_id` (required by AstroToo firmware)
/// and returns the parallel `ItemIdList`.
pub fn ensure_item_ids(items: &mut [AstroTooClockItem]) -> Vec<String> {
    let mut ids = Vec::with_capacity(items.len());
    for (idx, item) in items.iter_mut().enumerate() {
        let trimmed = item.item_id.trim();
        if trimmed.is_empty() {
            item.item_id = format!("DispItem_{}", idx + 1);
        } else if trimmed.len() != item.item_id.len() {
            item.item_id = trimmed.to_string();
        }
        ids.push(item.item_id.clone());
    }
    ids
}

/// Replaces any `font > 0` missing from `device_fonts` with the best available
/// font (preferring `font_type == 1` + `available_locally == true`, then
/// `available_locally`, then lowest ID).
pub fn remap_unavailable_fonts(items: &mut [AstroTooClockItem], device_fonts: &[AstroTooFont]) {
    if device_fonts.is_empty() {
        return;
    }
    let Some(best) = device_fonts.iter().max_by(|a, b| {
        let score = |f: &AstroTooFont| (u8::from(f.font_type == 1) * 4) + (u8::from(f.available_locally) * 2);
        score(a).cmp(&score(b)).then_with(|| b.id.cmp(&a.id))
    }) else {
        return;
    };

    for item in items.iter_mut() {
        if item.font == 0 {
            continue;
        }
        let requested = u64::from(item.font);
        if !device_fonts.iter().any(|f| f.id == requested) {
            item.font = best.id as u32;
        }
    }
}

/// Truncates a string to at most `max_bytes` UTF-8 bytes without splitting a
/// multi-byte character.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

// ---------------------------------------------------------------------------
// Baseline YCbCr 4:2:0 JPEG encoder & inspector
// ---------------------------------------------------------------------------

/// Verifies the exact baseline YCbCr 4:2:0 JPEG profile accepted by AstroToo's
/// hardware JPEG decoder. Returns `(width, height)`.
pub fn inspect_device_jpeg(bytes: &[u8]) -> Result<(u16, u16), String> {
    if bytes.len() < 16
        || bytes[0] != 0xFF
        || bytes[1] != 0xD8
        || bytes[bytes.len() - 2] != 0xFF
        || bytes[bytes.len() - 1] != 0xD9
    {
        return Err("JPEG SOI/EOI marker missing".to_string());
    }

    let mut offset = 2;
    while offset + 3 < bytes.len() {
        while offset < bytes.len() && bytes[offset] != 0xFF {
            offset += 1;
        }
        while offset < bytes.len() && bytes[offset] == 0xFF {
            offset += 1;
        }
        if offset >= bytes.len() {
            break;
        }
        let marker = bytes[offset];
        offset += 1;
        if marker == 0xD9 {
            break;
        }
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if offset + 1 >= bytes.len() {
            break;
        }
        let segment_len = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if segment_len < 2 || offset + segment_len > bytes.len() {
            return Err("JPEG segment length invalid".to_string());
        }
        if marker == 0xC2 {
            return Err("progressive JPEG is not supported by AstroToo".to_string());
        }
        if marker == 0xC0 {
            let data = offset + 2;
            if segment_len < 17 || data + 14 >= bytes.len() {
                return Err("JPEG SOF0 invalid".to_string());
            }
            let height = u16::from_be_bytes([bytes[data + 1], bytes[data + 2]]);
            let width = u16::from_be_bytes([bytes[data + 3], bytes[data + 4]]);
            let component_count = bytes[data + 5];
            let y_sampling = bytes[data + 7];
            let cb_sampling = bytes[data + 10];
            let cr_sampling = bytes[data + 13];
            if component_count != 3 || y_sampling != 0x22 || cb_sampling != 0x11 || cr_sampling != 0x11
            {
                return Err("JPEG must use YCbCr 4:2:0 sampling".to_string());
            }
            return Ok((width, height));
        }
        if marker == 0xDA {
            break;
        }
        offset += segment_len;
    }

    Err("JPEG baseline SOF0 marker missing".to_string())
}

/// Flattens `src` onto solid `bg_rgb` and cover-crops it to `target_w × target_h`.
fn cover_fit_rgb(src: &RgbaImage, target_w: u32, target_h: u32, bg_rgb: [u8; 3]) -> image::RgbImage {
    let tw = target_w.clamp(1, ASTROTOO_CANVAS_SIZE);
    let th = target_h.clamp(1, ASTROTOO_CANVAS_SIZE);
    let mut canvas = RgbaImage::from_pixel(tw, th, Rgba([bg_rgb[0], bg_rgb[1], bg_rgb[2], 255]));
    let (w, h) = src.dimensions();
    if w > 0 && h > 0 {
        let scale = (tw as f64 / w as f64).max(th as f64 / h as f64);
        let new_w = ((w as f64 * scale).round() as u32).max(tw);
        let new_h = ((h as f64 * scale).round() as u32).max(th);
        let resized = if (new_w, new_h) == (w, h) {
            src.clone()
        } else {
            resize(src, new_w, new_h, FilterType::Lanczos3)
        };
        let crop_x = (new_w - tw) / 2;
        let crop_y = (new_h - th) / 2;
        let cropped = crop_imm(&resized, crop_x, crop_y, tw, th).to_image();
        composite_overlay(&mut canvas, &cropped, 0, 0);
    }
    DynamicImage::ImageRgba8(canvas).to_rgb8()
}

/// Encodes an RGB image as a baseline YCbCr 4:2:0 JPEG at the given quality.
fn encode_rgb_baseline_420(rgb: &image::RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut encoder = JpegEncoder::new(&mut buf, quality);
    encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
    encoder.set_progressive(false);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width() as u16,
            rgb.height() as u16,
            JpegColorType::Rgb,
        )
        .map_err(|e| format!("Failed to encode AstroToo JPEG: {}", e))?;
    Ok(buf)
}

/// Cover-crops `img` to `width × height` (clamped `1..=480`) and encodes it as
/// a baseline YCbCr 4:2:0 JPEG strictly under `max_bytes`.
pub fn encode_astrotoo_jpeg_sized(
    img: &DynamicImage,
    width: u32,
    height: u32,
    max_bytes: usize,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, String> {
    let tw = width.clamp(1, ASTROTOO_CANVAS_SIZE);
    let th = height.clamp(1, ASTROTOO_CANVAS_SIZE);
    let rgb = cover_fit_rgb(&img.to_rgba8(), tw, th, bg_rgb);

    let mut last_buf = Vec::new();
    for quality in [82u8, 74, 65, 55, 45, 35, 28] {
        let buf = encode_rgb_baseline_420(&rgb, quality)?;
        let (w, h) = inspect_device_jpeg(&buf)?;
        if u32::from(w) != tw || u32::from(h) != th {
            return Err(format!("JPEG dimensions changed to {}x{}", w, h));
        }
        if buf.len() < max_bytes {
            return Ok(buf);
        }
        last_buf = buf;
    }

    Err(format!(
        "AstroToo JPEG exceeds {} bytes (smallest: {} bytes)",
        max_bytes,
        last_buf.len()
    ))
}

/// Resizes `img` to 480×480 and encodes it as a baseline YCbCr 4:2:0 JPEG
/// strictly under `ASTROTOO_JPEG_MAX_BYTES`.
pub fn encode_astrotoo_jpeg(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let rgb = img
        .resize_exact(
            ASTROTOO_CANVAS_SIZE,
            ASTROTOO_CANVAS_SIZE,
            FilterType::Lanczos3,
        )
        .to_rgb8();

    let mut last_buf = Vec::new();
    for quality in [82u8, 74, 65, 55, 45] {
        let buf = encode_rgb_baseline_420(&rgb, quality)?;
        let (w, h) = inspect_device_jpeg(&buf)?;
        if u32::from(w) != ASTROTOO_CANVAS_SIZE || u32::from(h) != ASTROTOO_CANVAS_SIZE {
            return Err(format!("JPEG dimensions changed to {}x{}", w, h));
        }
        if buf.len() < ASTROTOO_JPEG_MAX_BYTES {
            return Ok(buf);
        }
        last_buf = buf;
    }

    Err(format!(
        "AstroToo JPEG exceeds {} bytes (smallest: {} bytes)",
        ASTROTOO_JPEG_MAX_BYTES,
        last_buf.len()
    ))
}

// ---------------------------------------------------------------------------
// DIVM animation container, slot asset preparation & USTAR tar builder
// ---------------------------------------------------------------------------

pub fn is_divm_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..4] == b"DIVM"
}

fn is_webp_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

fn is_png_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
}

fn is_gif_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a")
}

/// Validates a DIVM container (`"DIVM"` + `u16 LE frame_count` + `u16 LE delay_ms`
/// + `u32 LE offsets[frame_count]` + concatenated frame payloads).
/// Returns `(frame_count, frame_delay_ms)`.
pub fn validate_divm_bytes(bytes: &[u8]) -> Result<(u16, u16), String> {
    if !is_divm_bytes(bytes) {
        return Err("Missing DIVM magic header".to_string());
    }
    let frame_count = u16::from_le_bytes([bytes[4], bytes[5]]);
    let frame_delay_ms = u16::from_le_bytes([bytes[6], bytes[7]]);
    if frame_count == 0 || frame_count > 2000 {
        return Err(format!("Invalid DIVM frame count: {}", frame_count));
    }
    let data_start = 8usize + usize::from(frame_count) * 4;
    if data_start > bytes.len() {
        return Err("Truncated DIVM frame offset table".to_string());
    }
    let data_len = bytes.len() - data_start;
    let mut prev_offset = 0usize;
    for i in 0..usize::from(frame_count) {
        let p = 8 + i * 4;
        let offset = u32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]) as usize;
        if offset > data_len {
            return Err("DIVM frame offset out of bounds".to_string());
        }
        if i == 0 && offset != 0 {
            return Err("DIVM first frame offset must be 0".to_string());
        }
        if i > 0 && offset <= prev_offset {
            return Err("DIVM frame offsets must be strictly increasing".to_string());
        }
        prev_offset = offset;
    }
    if prev_offset >= data_len {
        return Err("DIVM last frame is empty".to_string());
    }
    Ok((frame_count, frame_delay_ms))
}

fn subsample_indices(total: usize, target: usize) -> Vec<usize> {
    if target >= total {
        return (0..total).collect();
    }
    (0..target)
        .map(|i| ((i * total) / target).min(total - 1))
        .collect()
}

fn serialize_divm(frames: &[Vec<u8>], delay_ms: u16) -> Vec<u8> {
    let total_payload: usize = frames.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(8 + frames.len() * 4 + total_payload);
    out.extend_from_slice(b"DIVM");
    out.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    out.extend_from_slice(&delay_ms.to_le_bytes());
    let mut offset = 0u32;
    for frame in frames {
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.saturating_add(frame.len() as u32);
    }
    for frame in frames {
        out.extend_from_slice(frame);
    }
    out
}

/// Packs RGBA animation frames into an AstroToo `DIVM` container of baseline
/// YCbCr 4:2:0 JPEGs, adaptively tuning JPEG quality and frame count to stay
/// under `ASTROTOO_DIVM_TARGET_BYTES` (with `ASTROTOO_DIVM_HARD_CAP_BYTES` as fallback).
pub fn encode_divm(
    frames_rgba: &[RgbaImage],
    delay_ms: u16,
    width: u32,
    height: u32,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, String> {
    if frames_rgba.is_empty() {
        return Err("Cannot encode empty DIVM animation".to_string());
    }
    let tw = width.clamp(1, ASTROTOO_CANVAS_SIZE);
    let th = height.clamp(1, ASTROTOO_CANVAS_SIZE);
    let base_delay = (delay_ms as f64).clamp(20.0, 10_000.0);

    let initial_count = frames_rgba.len().min(ASTROTOO_DIVM_MAX_FRAMES);
    let mut current_indices = subsample_indices(frames_rgba.len(), initial_count);
    let mut current_delay = (base_delay * (frames_rgba.len() as f64 / initial_count as f64))
        .round()
        .clamp(20.0, 10_000.0) as u16;

    let mut smallest: Option<Vec<u8>> = None;

    loop {
        let rgb_frames: Vec<image::RgbImage> = current_indices
            .iter()
            .map(|&idx| cover_fit_rgb(&frames_rgba[idx], tw, th, bg_rgb))
            .collect();

        for quality in [78u8, 65, 52, 40] {
            let mut jpeg_frames = Vec::with_capacity(rgb_frames.len());
            for rgb in &rgb_frames {
                jpeg_frames.push(encode_rgb_baseline_420(rgb, quality)?);
            }
            let divm = serialize_divm(&jpeg_frames, current_delay);
            if divm.len() <= ASTROTOO_DIVM_TARGET_BYTES {
                validate_divm_bytes(&divm)?;
                return Ok(divm);
            }
            if smallest
                .as_ref()
                .map_or(true, |prev| divm.len() < prev.len())
            {
                smallest = Some(divm);
            }
        }

        if current_indices.len() <= ASTROTOO_DIVM_MIN_FRAMES {
            break;
        }
        let next_count = (current_indices.len() / 2).max(ASTROTOO_DIVM_MIN_FRAMES);
        current_indices = subsample_indices(frames_rgba.len(), next_count);
        current_delay = (base_delay * (frames_rgba.len() as f64 / next_count as f64))
            .round()
            .clamp(20.0, 10_000.0) as u16;
    }

    if let Some(best) = smallest {
        if best.len() <= ASTROTOO_DIVM_HARD_CAP_BYTES {
            validate_divm_bytes(&best)?;
            return Ok(best);
        }
        return Err(format!(
            "Animated DIVM exceeds {} bytes (smallest: {} bytes)",
            ASTROTOO_DIVM_HARD_CAP_BYTES,
            best.len()
        ));
    }

    Err("Failed to encode DIVM animation".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSlotAsset {
    pub ext: &'static str,
    pub bytes: Vec<u8>,
}

/// Validates and/or transcodes an element asset for an AstroToo USTAR bundle slot
/// (`wf_validate_bundle_slot_image_file` accepts JPEG, WebP, PNG, and DIVM).
pub fn prepare_astrotoo_slot_asset(
    raw_bytes: &[u8],
    target_w: u32,
    target_h: u32,
    bg_rgb: [u8; 3],
) -> Result<PreparedSlotAsset, String> {
    if raw_bytes.is_empty() {
        return Err("Element asset is empty".to_string());
    }
    let tw = target_w.clamp(1, ASTROTOO_CANVAS_SIZE);
    let th = target_h.clamp(1, ASTROTOO_CANVAS_SIZE);

    if is_divm_bytes(raw_bytes) {
        if raw_bytes.len() > ASTROTOO_SLOT_MAX_PASSTHROUGH_BYTES {
            return Err(format!(
                "DIVM asset exceeds {} bytes",
                ASTROTOO_SLOT_MAX_PASSTHROUGH_BYTES
            ));
        }
        validate_divm_bytes(raw_bytes)?;
        return Ok(PreparedSlotAsset {
            ext: "bin",
            bytes: raw_bytes.to_vec(),
        });
    }

    if is_webp_bytes(raw_bytes) {
        if raw_bytes.len() > ASTROTOO_SLOT_MAX_PASSTHROUGH_BYTES {
            return Err(format!(
                "WebP asset exceeds {} bytes",
                ASTROTOO_SLOT_MAX_PASSTHROUGH_BYTES
            ));
        }
        return Ok(PreparedSlotAsset {
            ext: "webp",
            bytes: raw_bytes.to_vec(),
        });
    }

    if is_gif_bytes(raw_bytes) {
        let decoder = GifDecoder::new(Cursor::new(raw_bytes))
            .map_err(|e| format!("Failed to decode GIF: {}", e))?;
        let mut frames = Vec::new();
        let mut total_delay = 0f64;
        for frame_res in decoder.into_frames() {
            let frame = frame_res.map_err(|e| format!("Failed to decode GIF frame: {}", e))?;
            let (numer, denom) = frame.delay().numer_denom_ms();
            let ms = if denom == 0 {
                100.0
            } else {
                let raw = numer as f64 / denom as f64;
                if raw < 20.0 {
                    100.0
                } else {
                    raw.min(10_000.0)
                }
            };
            total_delay += ms;
            frames.push(frame.into_buffer());
        }
        if frames.is_empty() {
            return Err("GIF contains no frames".to_string());
        }
        if frames.len() > 1 {
            let avg_delay = (total_delay / frames.len() as f64)
                .round()
                .clamp(20.0, 10_000.0) as u16;
            let bytes = encode_divm(&frames, avg_delay, tw, th, bg_rgb)?;
            return Ok(PreparedSlotAsset { ext: "bin", bytes });
        }
        let img = DynamicImage::ImageRgba8(frames.into_iter().next().unwrap());
        let bytes = encode_astrotoo_jpeg_sized(&img, tw, th, ASTROTOO_JPEG_MAX_BYTES, bg_rgb)?;
        return Ok(PreparedSlotAsset { ext: "jpg", bytes });
    }

    if is_png_bytes(raw_bytes) {
        let img = image::load_from_memory(raw_bytes)
            .map_err(|e| format!("Failed to decode PNG: {}", e))?;
        if img.width() <= ASTROTOO_CANVAS_SIZE
            && img.height() <= ASTROTOO_CANVAS_SIZE
            && raw_bytes.len() <= ASTROTOO_JPEG_MAX_BYTES
        {
            return Ok(PreparedSlotAsset {
                ext: "png",
                bytes: raw_bytes.to_vec(),
            });
        }
        let resized = img.resize_to_fill(tw, th, FilterType::Lanczos3);
        let mut png_out = Cursor::new(Vec::new());
        resized
            .write_to(&mut png_out, ImageOutputFormat::Png)
            .map_err(|e| format!("Failed to encode PNG: {}", e))?;
        let png_bytes = png_out.into_inner();
        if png_bytes.len() <= ASTROTOO_JPEG_MAX_BYTES {
            return Ok(PreparedSlotAsset {
                ext: "png",
                bytes: png_bytes,
            });
        }
        let bytes = encode_astrotoo_jpeg_sized(&resized, tw, th, ASTROTOO_JPEG_MAX_BYTES, bg_rgb)?;
        return Ok(PreparedSlotAsset { ext: "jpg", bytes });
    }

    let img = image::load_from_memory(raw_bytes)
        .map_err(|e| format!("Failed to decode image asset: {}", e))?;
    let bytes = encode_astrotoo_jpeg_sized(&img, tw, th, ASTROTOO_JPEG_MAX_BYTES, bg_rgb)?;
    Ok(PreparedSlotAsset { ext: "jpg", bytes })
}

fn write_tar_octal(header: &mut [u8], offset: usize, len: usize, value: u64) {
    let text = format!("{:0width$o}\0", value, width = len - 1);
    let bytes = text.as_bytes();
    let copy_len = bytes.len().min(len);
    header[offset..offset + len].fill(0);
    header[offset..offset + copy_len].copy_from_slice(&bytes[bytes.len() - copy_len..]);
}

/// Builds an uncompressed POSIX USTAR `.tar` archive matching AstroToo firmware
/// and `divoom-watchface-visual-editor_AstroToo`'s `buildTarArchiveBytes`.
pub fn build_ustar_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mtime = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut out = Vec::new();
    for (name, data) in entries {
        let mut header = [0u8; 512];
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len().min(100);
        header[..name_len].copy_from_slice(&name_bytes[..name_len]);
        write_tar_octal(&mut header, 100, 8, 0o644);
        write_tar_octal(&mut header, 108, 8, 0);
        write_tar_octal(&mut header, 116, 8, 0);
        write_tar_octal(&mut header, 124, 12, data.len() as u64);
        write_tar_octal(&mut header, 136, 12, mtime);
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..262].copy_from_slice(b"ustar");
        header[262] = 0;
        header[263..265].copy_from_slice(b"00");

        let checksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        let chk_str = format!("{:06o}\0 ", checksum);
        header[148..156].copy_from_slice(&chk_str.as_bytes()[..8]);

        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        if pad > 0 {
            out.resize(out.len() + pad, 0);
        }
    }
    out.resize(out.len() + 1024, 0);
    out
}

// ---------------------------------------------------------------------------
// Multipart wire serializer
// ---------------------------------------------------------------------------

/// Builds the exact multipart/form-data body expected by AstroToo's firmware
/// HTTP parser:
/// 1. Part 1: `name="json"; filename="cmd.json"` with explicit `Content-Length`.
/// 2. Part 2: `name="<timestamp_ms>"; filename="<filename>"` with explicit `Content-Length`.
pub fn build_multipart_body(
    meta_json: &[u8],
    file_bytes: &[u8],
    filename: &str,
    boundary: &str,
) -> (Vec<u8>, String) {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let head_json = format!(
        "--{b}\r\n\
         Content-Disposition: form-data; name=\"json\"; filename=\"cmd.json\"\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {len}\r\n\r\n",
        b = boundary,
        len = meta_json.len(),
    );
    let head_file = format!(
        "\r\n--{b}\r\n\
         Content-Disposition: form-data; name=\"{ts}\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Length: {len}\r\n\r\n",
        b = boundary,
        ts = ts_ms,
        name = filename,
        len = file_bytes.len(),
    );
    let end = format!("\r\n--{b}--\r\n", b = boundary);

    let mut body = Vec::with_capacity(
        head_json.len() + meta_json.len() + head_file.len() + file_bytes.len() + end.len(),
    );
    body.extend_from_slice(head_json.as_bytes());
    body.extend_from_slice(meta_json);
    body.extend_from_slice(head_file.as_bytes());
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(end.as_bytes());

    let content_type = format!("multipart/form-data; boundary={}", boundary);
    (body, content_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_appends_default_port_only_when_missing() {
        assert_eq!(
            astrotoo_url("192.168.1.88", "/divoom_api"),
            "http://192.168.1.88:9000/divoom_api"
        );
        assert_eq!(
            astrotoo_url("192.168.1.88", "create_local_clock"),
            "http://192.168.1.88:9000/create_local_clock"
        );
        assert_eq!(
            astrotoo_url("127.0.0.1:45678", "/divoom_api"),
            "http://127.0.0.1:45678/divoom_api"
        );
    }

    #[test]
    fn envelope_has_required_fields_and_merges_extra() {
        let env = build_envelope(
            "Device/GetLocalClockInfo",
            Some(300396998),
            json!({ "UseCurrentDisplayClock": true }),
        );
        assert_eq!(env["Command"], "Device/GetLocalClockInfo");
        assert_eq!(env["ReturnCode"], 0);
        assert_eq!(env["ReturnMessage"], "");
        assert_eq!(env["DeviceType"], "AstroToo");
        assert_eq!(env["DeviceId"], 300396998);
        assert_eq!(env["UseCurrentDisplayClock"], true);
        assert!(env["PacketFlag"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn response_checker_requires_zero_return_code() {
        assert!(check_astrotoo_response(json!({ "ReturnCode": 0, "Ok": true })).is_ok());
        assert!(check_astrotoo_response(json!({ "Ok": true })).is_err());
        let err = check_astrotoo_response(json!({
            "ReturnCode": 2,
            "ReturnMessage": "bad clock"
        }))
        .unwrap_err();
        assert_eq!(err, "bad clock");
        let err = check_astrotoo_response(json!({ "ReturnCode": 7 })).unwrap_err();
        assert!(err.contains("7"), "{err}");
    }

    #[test]
    fn encode_astrotoo_jpeg_produces_valid_baseline_420_480x480() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(200, 120, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, ((x + y) % 255) as u8])
        }));
        let jpeg = encode_astrotoo_jpeg(&img).unwrap();
        assert!(jpeg.len() < ASTROTOO_JPEG_MAX_BYTES);
        assert_eq!(inspect_device_jpeg(&jpeg).unwrap(), (480, 480));
    }

    #[test]
    fn inspect_device_jpeg_rejects_progressive_and_444() {
        // Construct a minimal fake JPEG with SOF2 (progressive).
        let fake_prog = vec![
            0xFF, 0xD8, 0xFF, 0xC2, 0x00, 0x11, 0x08, 0x01, 0xE0, 0x01, 0xE0, 0x03, 0x01, 0x22,
            0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];
        assert!(inspect_device_jpeg(&fake_prog)
            .unwrap_err()
            .contains("progressive"));

        // Construct a baseline JPEG encoded with 4:4:4 sampling.
        let mut buf_444 = Vec::new();
        let img = image::RgbImage::from_pixel(32, 32, image::Rgb([10, 20, 30]));
        let mut enc = JpegEncoder::new(&mut buf_444, 80);
        enc.set_sampling_factor(SamplingFactor::R_4_4_4);
        enc.encode(img.as_raw(), 32, 32, JpegColorType::Rgb).unwrap();
        assert!(inspect_device_jpeg(&buf_444)
            .unwrap_err()
            .contains("4:2:0"));
    }

    #[test]
    fn multipart_body_matches_firmware_wire_format() {
        let meta = br#"{"Command":"Device/CreateLocalClock"}"#;
        let file = b"\xff\xd8FAKE\xff\xd9";
        let (body, ct) = build_multipart_body(meta, file, "clock_bg.jpg", BOUNDARY_CREATE);
        assert_eq!(ct, format!("multipart/form-data; boundary={}", BOUNDARY_CREATE));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("Content-Disposition: form-data; name=\"json\"; filename=\"cmd.json\""));
        assert!(text.contains(&format!("Content-Length: {}", meta.len())));
        assert!(text.contains("filename=\"clock_bg.jpg\""));
        assert!(text.contains(&format!("Content-Length: {}", file.len())));
        assert!(text.ends_with(&format!("\r\n--{}--\r\n", BOUNDARY_CREATE)));
    }

    #[test]
    fn parse_clock_info_and_extract_id() {
        let raw = json!({
            "ReturnCode": 0,
            "ClockId": 60012,
            "ClockName": "My Face",
            "ItemList": [{
                "item_id": "DispItem_1",
                "disp": 4,
                "font": 6,
                "size": 96,
                "x": 20,
                "y": 40,
                "w": 300,
                "h": 100,
                "alig": 4,
                "color_1": "#00ff00"
            }]
        });
        let info = parse_clock_info(&raw);
        assert_eq!(info.clock_id, 60012);
        assert_eq!(info.clock_name, "My Face");
        assert_eq!(info.items.len(), 1);
        assert_eq!(info.items[0].alig, 4);
        assert_eq!(info.items[0].color_1, "#00ff00");

        assert_eq!(extract_clock_id(&json!({ "ReturnData": { "ClockId": 77 } })), Some(77));
        assert_eq!(extract_clock_id(&json!({ "ClockId": 0 })), None);
    }

    #[test]
    fn ensure_item_ids_fills_empty_entries() {
        let mut items = vec![
            serde_json::from_value::<AstroTooClockItem>(json!({ "disp": 4 })).unwrap(),
            serde_json::from_value::<AstroTooClockItem>(json!({ "disp": 6, "item_id": "week_1" }))
                .unwrap(),
        ];
        let ids = ensure_item_ids(&mut items);
        assert_eq!(ids, vec!["DispItem_1", "week_1"]);
        assert_eq!(items[0].item_id, "DispItem_1");
    }

    #[test]
    fn remap_unavailable_fonts_prefers_local_vector_font() {
        let fonts = vec![
            AstroTooFont { id: 10, font_type: 0, name: "Bmp".into(), available_locally: true },
            AstroTooFont { id: 28, font_type: 1, name: "OPPOSans".into(), available_locally: false },
            AstroTooFont { id: 12, font_type: 1, name: "Bebas".into(), available_locally: true },
            AstroTooFont { id: 6, font_type: 1, name: "Heavy".into(), available_locally: true },
        ];
        let mut items = vec![
            serde_json::from_value::<AstroTooClockItem>(json!({ "disp": 4, "font": 999 })).unwrap(),
            serde_json::from_value::<AstroTooClockItem>(json!({ "disp": 6, "font": 28 })).unwrap(),
        ];
        remap_unavailable_fonts(&mut items, &fonts);
        assert_eq!(items[0].font, 6, "prefers type 1, local, lowest ID");
        assert_eq!(items[1].font, 28, "keeps available font");
    }

    #[test]
    fn parse_brightness_parses_and_clamps() {
        assert_eq!(parse_brightness(&json!({ "Brightness": 60 })), Some(60));
        assert_eq!(parse_brightness(&json!({ "Brightness": "42" })), Some(42));
        assert_eq!(parse_brightness(&json!({ "Brightness": 150 })), Some(100));
        assert_eq!(parse_brightness(&json!({ "Brightness": 0 })), Some(0));
        assert_eq!(parse_brightness(&json!({ "Brightness": "bad" })), None);
        assert_eq!(parse_brightness(&json!({})), None);
    }

    fn make_test_gif(w: u32, h: u32, colors: &[[u8; 4]], delay_ms: u32) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame};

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
    fn build_ustar_archive_writes_valid_headers_and_trailer() {
        let data_a = b"hello";
        let data_b = vec![0xABu8; 600];
        let tar = build_ustar_archive(&[("clock_bg.jpg", data_a), ("element_0.bin", &data_b)]);
        // 512 (hdr a) + 512 (data a padded) + 512 (hdr b) + 1024 (data b padded) + 1024 (trailer)
        assert_eq!(tar.len(), 512 + 512 + 512 + 1024 + 1024);
        assert_eq!(&tar[257..262], b"ustar");
        assert_eq!(&tar[263..265], b"00");
        assert!(tar[..100].starts_with(b"clock_bg.jpg\0"));
        assert_eq!(&tar[512..512 + data_a.len()], data_a);
        assert!(tar[1024..1124].starts_with(b"element_0.bin\0"));
        assert_eq!(&tar[1536..1536 + data_b.len()], data_b.as_slice());
        assert!(tar[tar.len() - 1024..].iter().all(|&b| b == 0));

        // Verify header checksum for entry 0.
        let expected_sum: u32 = tar[..148]
            .iter()
            .chain(std::iter::repeat(&b' ').take(8))
            .chain(&tar[156..512])
            .map(|&b| u32::from(b))
            .sum();
        let chk_field = std::str::from_utf8(&tar[148..154]).unwrap();
        assert_eq!(u32::from_str_radix(chk_field.trim(), 8).unwrap(), expected_sum);
    }

    #[test]
    fn encode_divm_and_validate_roundtrip() {
        let frames = vec![
            RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 255])),
            RgbaImage::from_pixel(64, 64, Rgba([0, 255, 0, 255])),
            RgbaImage::from_pixel(64, 64, Rgba([0, 0, 255, 255])),
        ];
        let divm = encode_divm(&frames, 120, 64, 64, [0, 0, 0]).unwrap();
        assert!(is_divm_bytes(&divm));
        let (fc, delay) = validate_divm_bytes(&divm).unwrap();
        assert_eq!((fc, delay), (3, 120));
        assert!(divm.len() <= ASTROTOO_DIVM_TARGET_BYTES);

        // Verify first frame is baseline YCbCr 4:2:0 JPEG.
        let data_start = 8 + 3 * 4;
        let f0_end = data_start + u32::from_le_bytes(divm[12..16].try_into().unwrap()) as usize;
        assert_eq!(inspect_device_jpeg(&divm[data_start..f0_end]).unwrap(), (64, 64));

        // Reject invalid headers/offsets.
        assert!(validate_divm_bytes(b"NOPE0000").is_err());
        let mut bad = divm.clone();
        bad[8] = 5; // first offset != 0
        assert!(validate_divm_bytes(&bad).is_err());
    }

    #[test]
    fn prepare_slot_asset_handles_gif_webp_png_and_jpeg() {
        // Animated GIF -> DIVM .bin
        let gif = make_test_gif(
            32,
            32,
            &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]],
            90,
        );
        let prep_gif = prepare_astrotoo_slot_asset(&gif, 64, 64, [0, 0, 0]).unwrap();
        assert_eq!(prep_gif.ext, "bin");
        assert!(validate_divm_bytes(&prep_gif.bytes).is_ok());

        // Single-frame GIF -> baseline 4:2:0 .jpg
        let static_gif = make_test_gif(32, 32, &[[200, 100, 50, 255]], 100);
        let prep_sgif = prepare_astrotoo_slot_asset(&static_gif, 48, 48, [0, 0, 0]).unwrap();
        assert_eq!(prep_sgif.ext, "jpg");
        assert_eq!(inspect_device_jpeg(&prep_sgif.bytes).unwrap(), (48, 48));

        // WebP passthrough
        let fake_webp = b"RIFF\x18\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x02\x00\x00\x00\x0f\x00\x00\x0f\x00\x00ANIM";
        let prep_webp = prepare_astrotoo_slot_asset(fake_webp, 100, 100, [0, 0, 0]).unwrap();
        assert_eq!(prep_webp.ext, "webp");
        assert_eq!(prep_webp.bytes, fake_webp);

        // Small PNG passthrough (preserves alpha)
        let mut png_buf = Cursor::new(Vec::new());
        RgbaImage::from_pixel(32, 32, Rgba([10, 20, 30, 128]))
            .write_to(&mut png_buf, ImageOutputFormat::Png)
            .unwrap();
        let png_bytes = png_buf.into_inner();
        let prep_png = prepare_astrotoo_slot_asset(&png_bytes, 32, 32, [0, 0, 0]).unwrap();
        assert_eq!(prep_png.ext, "png");
        assert_eq!(prep_png.bytes, png_bytes);

        // 4:4:4 JPEG -> re-encoded to baseline 4:2:0 .jpg
        let mut jpg_444 = Vec::new();
        let rgb = image::RgbImage::from_pixel(40, 40, image::Rgb([120, 30, 200]));
        let mut enc = JpegEncoder::new(&mut jpg_444, 85);
        enc.set_sampling_factor(SamplingFactor::R_4_4_4);
        enc.encode(rgb.as_raw(), 40, 40, JpegColorType::Rgb).unwrap();
        let prep_jpg = prepare_astrotoo_slot_asset(&jpg_444, 32, 32, [0, 0, 0]).unwrap();
        assert_eq!(prep_jpg.ext, "jpg");
        assert_eq!(inspect_device_jpeg(&prep_jpg.bytes).unwrap(), (32, 32));
    }
}
