//! Pure protocol builders, parsers, multipart wire serializer, and baseline
//! YCbCr 4:2:0 JPEG encoder/inspector for Divoom **AstroToo** (Hardware 530,
//! 480×480 display, LAN HTTP API on port 9000).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use image::imageops::FilterType;
use image::DynamicImage;
use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder, SamplingFactor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const ASTROTOO_HTTP_PORT: u16 = 9000;
pub const ASTROTOO_CANVAS_SIZE: u32 = 480;
pub const ASTROTOO_JPEG_MAX_BYTES: usize = 500 * 1024;
pub const CLOUD_CHINA_REVIEW_BASE: &str = "https://appchina.divoom-gz.com";
pub const CLOUD_CHINA_STORE_BASE: &str = "http://appchina.divoom-gz.com:9506";
pub const DIVOOM_CDN_BASE: &str = "https://f.divoom-gz.com/";
/// Fallback DeviceId used for browsing the public AstroToo catalogue when a
/// device was added manually by IP without a cloud DeviceId.
pub const DEFAULT_CATALOG_DEVICE_ID: u64 = 300396998;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooStoreCategory {
    pub classify_id: u64,
    pub name: String,
    pub icon_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooStoreClock {
    pub clock_id: u64,
    pub name: String,
    pub preview_url: String,
    pub device_image_url: String,
    pub clock_type: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooStoreClockDetail {
    pub clock_id: u64,
    pub name: String,
    pub preview_url: String,
    pub device_image_url: String,
    pub items: Vec<AstroTooClockItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooClockConfigItem {
    pub item_type: i32,
    pub item_id: String,
    pub item_name: String,
    pub item_value: String,
    pub item_value_name: String,
    pub invisible: bool,
    pub selection_ids: Vec<String>,
    pub selection_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooClockConfig {
    pub clock_id: u64,
    pub items: Vec<AstroTooClockConfigItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstroTooClockConfigUpdateItem {
    pub item_type: i32,
    pub item_id: String,
    pub item_value: String,
    pub item_value_name: String,
}

// ---------------------------------------------------------------------------
// Parsers & helpers
// ---------------------------------------------------------------------------

fn value_to_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn value_to_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}

fn value_to_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        _ => false,
    }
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

/// Resolves a Divoom CDN path (`group1/...`) to a full HTTPS URL.
pub fn resolve_cdn_url(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    format!("{}{}", DIVOOM_CDN_BASE, trimmed.trim_start_matches('/'))
}

pub fn parse_store_categories(json: &Value) -> Vec<AstroTooStoreCategory> {
    let Some(list) = json.get("ClassifyList").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|row| {
            let classify_id = row
                .get("ClassifyId")
                .and_then(value_to_u64)
                .filter(|&id| id > 0)?;
            let name = ["ClassifyNameEn", "ClassifyName"]
                .iter()
                .find_map(|k| {
                    row.get(*k)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("Category #{}", classify_id));
            let icon_url = row
                .get("FileId")
                .and_then(Value::as_str)
                .map(resolve_cdn_url)
                .unwrap_or_default();
            Some(AstroTooStoreCategory {
                classify_id,
                name,
                icon_url,
            })
        })
        .collect()
}

pub fn parse_store_clocks(json: &Value) -> Vec<AstroTooStoreClock> {
    let Some(list) = json.get("ClockList").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|row| {
            let clock_id = row
                .get("ClockId")
                .and_then(value_to_u64)
                .filter(|&id| id > 0)?;
            let name = row
                .get("ClockName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let device_image_url = row
                .get("DeviceImageId")
                .and_then(Value::as_str)
                .map(resolve_cdn_url)
                .unwrap_or_default();
            let preview_raw = row
                .get("ImagePixelId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let preview_url = preview_raw
                .map(resolve_cdn_url)
                .unwrap_or_else(|| device_image_url.clone());
            let clock_type = row.get("ClockType").and_then(value_to_u64).unwrap_or(0) as u32;
            Some(AstroTooStoreClock {
                clock_id,
                name,
                preview_url,
                device_image_url,
                clock_type,
            })
        })
        .collect()
}

pub fn parse_store_clock_detail(json: &Value, fallback_clock_id: u64) -> AstroTooStoreClockDetail {
    let clock_id = extract_clock_id(json).unwrap_or(fallback_clock_id);
    let name = ["NameEn", "NameCn", "ClockName"]
        .iter()
        .find_map(|k| {
            json.get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("Clock #{}", clock_id));
    let preview_url = ["AppImageUrl", "DevicePreviewImageUrl", "ImagePixelId"]
        .iter()
        .find_map(|k| {
            json.get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(resolve_cdn_url)
        })
        .unwrap_or_default();
    let device_image_url = json
        .get("DeviceImageUrl")
        .and_then(Value::as_str)
        .map(resolve_cdn_url)
        .unwrap_or_default();
    let items = json
        .get("ItemList")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| serde_json::from_value::<AstroTooClockItem>(v.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    AstroTooStoreClockDetail {
        clock_id,
        name,
        preview_url,
        device_image_url,
        items,
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        _ => String::new(),
    }
}

fn value_to_string_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|arr| arr.iter().map(value_to_string).collect())
        .unwrap_or_default()
}

pub fn parse_clock_config(json: &Value, clock_id: u64) -> AstroTooClockConfig {
    let items = json
        .get("ItemList")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|row| {
                    let item_type = row.get("ItemType").and_then(value_to_i64)? as i32;
                    let item_id = row
                        .get("ItemId")
                        .map(value_to_string)
                        .unwrap_or_default();
                    let item_name = row
                        .get("ItemName")
                        .map(value_to_string)
                        .unwrap_or_default();
                    let item_value = row
                        .get("ItemValue")
                        .map(value_to_string)
                        .unwrap_or_default();
                    let item_value_name = row
                        .get("ItemValueName")
                        .map(value_to_string)
                        .unwrap_or_default();
                    let invisible = row
                        .get("Invisible")
                        .map(value_to_bool)
                        .unwrap_or(false);
                    let selection_ids = value_to_string_vec(row.get("SelectionId"));
                    let selection_names = value_to_string_vec(row.get("SelectionName"));
                    Some(AstroTooClockConfigItem {
                        item_type,
                        item_id,
                        item_name,
                        item_value,
                        item_value_name,
                        invisible,
                        selection_ids,
                        selection_names,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    AstroTooClockConfig { clock_id, items }
}

pub fn serialize_clock_config_items(items: &[AstroTooClockConfigUpdateItem]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|it| {
                json!({
                    "ItemType": it.item_type,
                    "ItemId": it.item_id,
                    "ItemValue": it.item_value,
                    "ItemValueName": it.item_value_name,
                })
            })
            .collect(),
    )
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
        let mut buf = Vec::new();
        let mut encoder = JpegEncoder::new(&mut buf, quality);
        encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
        encoder.set_progressive(false);
        encoder
            .encode(
                rgb.as_raw(),
                ASTROTOO_CANVAS_SIZE as u16,
                ASTROTOO_CANVAS_SIZE as u16,
                JpegColorType::Rgb,
            )
            .map_err(|e| format!("Failed to encode AstroToo JPEG: {}", e))?;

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
    fn resolve_cdn_url_handles_relative_and_absolute_paths() {
        assert_eq!(resolve_cdn_url(""), "");
        assert_eq!(
            resolve_cdn_url("group1/M00/14/2B/test.webp"),
            "https://f.divoom-gz.com/group1/M00/14/2B/test.webp"
        );
        assert_eq!(
            resolve_cdn_url("/group1/a.png"),
            "https://f.divoom-gz.com/group1/a.png"
        );
        assert_eq!(
            resolve_cdn_url("https://example.com/x.png"),
            "https://example.com/x.png"
        );
    }

    #[test]
    fn parse_store_catalogue_responses() {
        let cats = parse_store_categories(&json!({
            "ReturnCode": 0,
            "ClassifyList": [
                { "ClassifyId": 4, "ClassifyName": "Classic", "FileId": "group1/c.png" },
                { "ClassifyId": 110, "ClassifyName": "Dash", "ClassifyNameEn": "Multi-Info Dashboards" }
            ]
        }));
        assert_eq!(cats.len(), 2);
        assert_eq!(cats[0].classify_id, 4);
        assert_eq!(cats[0].name, "Classic");
        assert_eq!(cats[0].icon_url, "https://f.divoom-gz.com/group1/c.png");
        assert_eq!(cats[1].name, "Multi-Info Dashboards");

        let clocks = parse_store_clocks(&json!({
            "ReturnCode": 0,
            "ClockList": [{
                "ClockId": 2214,
                "ClockName": "Minimalist Time",
                "ImagePixelId": "group1/prev.webp",
                "DeviceImageId": "group1/bg.png",
                "ClockType": 0
            }, {
                "ClockId": 3001,
                "ClockName": "Fallback Preview",
                "ImagePixelId": "",
                "DeviceImageId": "group1/only_bg.jpg"
            }]
        }));
        assert_eq!(clocks.len(), 2);
        assert_eq!(clocks[0].preview_url, "https://f.divoom-gz.com/group1/prev.webp");
        assert_eq!(clocks[0].device_image_url, "https://f.divoom-gz.com/group1/bg.png");
        assert_eq!(clocks[1].preview_url, "https://f.divoom-gz.com/group1/only_bg.jpg");

        let detail = parse_store_clock_detail(
            &json!({
                "ReturnCode": 0,
                "ClockId": 2214,
                "NameEn": "Minimalist Time",
                "AppImageUrl": "group1/app.webp",
                "DeviceImageUrl": "group1/bg.png",
                "ItemList": [{ "disp": 4, "font": 6, "size": 96, "x": 10, "y": 20, "w": 200, "h": 80, "alig": 3 }]
            }),
            0,
        );
        assert_eq!(detail.clock_id, 2214);
        assert_eq!(detail.name, "Minimalist Time");
        assert_eq!(detail.preview_url, "https://f.divoom-gz.com/group1/app.webp");
        assert_eq!(detail.device_image_url, "https://f.divoom-gz.com/group1/bg.png");
        assert_eq!(detail.items.len(), 1);
    }

    #[test]
    fn parse_and_serialize_clock_config() {
        let raw = json!({
            "ReturnCode": 0,
            "ItemList": [
                {
                    "ItemType": 6,
                    "ItemId": "DispId",
                    "ItemName": "World clock",
                    "ItemValue": "",
                    "ItemValueName": "",
                    "Invisible": 0
                },
                {
                    "ItemType": 2,
                    "ItemId": "TimeSiwtch1",
                    "ItemName": "switch",
                    "ItemValue": 1,
                    "ItemValueName": "",
                    "Invisible": 0
                },
                {
                    "ItemType": 7,
                    "ItemId": "CountDownMonth",
                    "ItemName": "Select Month",
                    "ItemValue": "8",
                    "ItemValueName": "8",
                    "SelectionId": ["1", "8"],
                    "SelectionName": ["Jan", "Aug"]
                }
            ]
        });
        let cfg = parse_clock_config(&raw, 1736);
        assert_eq!(cfg.clock_id, 1736);
        assert_eq!(cfg.items.len(), 3);
        assert_eq!(cfg.items[1].item_value, "1");
        assert_eq!(cfg.items[2].selection_ids, vec!["1", "8"]);
        assert_eq!(cfg.items[2].selection_names, vec!["Jan", "Aug"]);

        let updates = vec![AstroTooClockConfigUpdateItem {
            item_type: 0,
            item_id: "UserMessage".into(),
            item_value: "HELLO".into(),
            item_value_name: String::new(),
        }];
        let wire = serialize_clock_config_items(&updates);
        assert_eq!(
            wire,
            json!([{
                "ItemType": 0,
                "ItemId": "UserMessage",
                "ItemValue": "HELLO",
                "ItemValueName": ""
            }])
        );
    }
}
