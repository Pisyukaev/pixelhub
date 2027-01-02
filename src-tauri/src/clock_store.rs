//! Shared Divoom cloud store & watchface/dial configuration module for **all**
//! devices (AstroToo, Times Gate, Pixoo 64/32/16/Max/Mini, Ditoo*, etc.).
//!
//! Store & config endpoints live on `http://appchina.divoom-gz.com:9506` and use
//! the same JSON envelope for every device family; the cloud picks the right
//! catalogue from `DeviceId` (and `DeviceType`: `"AstroToo"` vs `"LCD"`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::astrotoo_protocol::{
    check_astrotoo_response, extract_clock_id, value_to_bool, value_to_i64, value_to_u64,
    AstroTooClockItem,
};
use crate::divoom_api::{get_5lcd_info_at, send_command};
use crate::divoom_protocol::{self as proto, CLOUD_BASE_URL};
use crate::draw_commands::get_lcd_info_from;

pub const CLOUD_CHINA_STORE_BASE: &str = "http://appchina.divoom-gz.com:9506";
pub const DIVOOM_CDN_BASE: &str = "https://f.divoom-gz.com/";

/// Fallback DeviceIds used when browsing the public Divoom store for a device
/// added manually by IP (without a cloud `DeviceId`).
pub const DEFAULT_ASTROTOO_CATALOG_DEVICE_ID: u64 = 300396998;
pub const DEFAULT_TIMES_GATE_CATALOG_DEVICE_ID: u64 = 300038420;
pub const DEFAULT_PIXOO_CATALOG_DEVICE_ID: u64 = 300000020;

const CLOUD_TIMEOUT: Duration = Duration::from_secs(10);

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

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))
}

// ---------------------------------------------------------------------------
// Data models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreCategory {
    pub classify_id: u64,
    pub name: String,
    pub icon_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreClock {
    pub clock_id: u64,
    pub name: String,
    pub preview_url: String,
    pub device_image_url: String,
    pub clock_type: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreClockDetail {
    pub clock_id: u64,
    pub name: String,
    pub preview_url: String,
    pub device_image_url: String,
    pub items: Vec<AstroTooClockItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockConfigItem {
    pub item_type: i32,
    pub item_id: String,
    pub item_name: String,
    pub item_value: String,
    pub item_value_name: String,
    pub invisible: bool,
    pub selection_ids: Vec<String>,
    pub selection_names: Vec<String>,
    pub show_by_other_item_id: String,
    pub show_by_other_item_value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockConfig {
    pub clock_id: u64,
    pub items: Vec<ClockConfigItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockConfigUpdateItem {
    pub item_type: i32,
    pub item_id: String,
    pub item_value: String,
    pub item_value_name: String,
}

// ---------------------------------------------------------------------------
// Pure helpers & parsers
// ---------------------------------------------------------------------------

/// Maps a PixelHub `device_type` string and optional cloud `device_id` to the
/// `(cloud_device_type, resolved_device_id)` pair sent to the Divoom store API.
pub fn resolve_store_device(
    device_type: Option<&str>,
    device_id: Option<u64>,
) -> (&'static str, u64) {
    let dt = device_type.unwrap_or_default().trim();
    let (cloud_type, fallback_id) = if dt == "AstroToo" {
        ("AstroToo", DEFAULT_ASTROTOO_CATALOG_DEVICE_ID)
    } else if dt == "Times Gate" {
        ("LCD", DEFAULT_TIMES_GATE_CATALOG_DEVICE_ID)
    } else {
        ("LCD", DEFAULT_PIXOO_CATALOG_DEVICE_ID)
    };
    let resolved_id = device_id.filter(|&id| id > 0).unwrap_or(fallback_id);
    (cloud_type, resolved_id)
}

pub fn build_store_envelope(
    command: &str,
    cloud_device_type: &str,
    device_id: u64,
    extra: Value,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("Command".to_string(), Value::String(command.to_string()));
    obj.insert("ReturnCode".to_string(), json!(0));
    obj.insert("ReturnMessage".to_string(), Value::String(String::new()));
    obj.insert(
        "DeviceType".to_string(),
        Value::String(cloud_device_type.to_string()),
    );
    obj.insert("DeviceId".to_string(), json!(device_id));
    obj.insert("PacketFlag".to_string(), json!(next_packet_flag()));

    if let Value::Object(map) = extra {
        for (k, v) in map {
            obj.insert(k, v);
        }
    }

    Value::Object(obj)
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

pub fn parse_store_categories(json: &Value) -> Vec<StoreCategory> {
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
            Some(StoreCategory {
                classify_id,
                name,
                icon_url,
            })
        })
        .collect()
}

pub fn parse_store_clocks(json: &Value) -> Vec<StoreClock> {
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
            Some(StoreClock {
                clock_id,
                name,
                preview_url,
                device_image_url,
                clock_type,
            })
        })
        .collect()
}

pub fn parse_store_clock_detail(json: &Value, fallback_clock_id: u64) -> StoreClockDetail {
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
    StoreClockDetail {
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

pub fn parse_clock_config(json: &Value, clock_id: u64) -> ClockConfig {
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
                    let show_by_other_item_id = row
                        .get("ShowByOtherItemId")
                        .map(value_to_string)
                        .unwrap_or_default();
                    let show_by_other_item_value = row
                        .get("ShowByOtherItemValue")
                        .map(value_to_string)
                        .unwrap_or_default();
                    Some(ClockConfigItem {
                        item_type,
                        item_id,
                        item_name,
                        item_value,
                        item_value_name,
                        invisible,
                        selection_ids,
                        selection_names,
                        show_by_other_item_id,
                        show_by_other_item_value,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    ClockConfig { clock_id, items }
}

pub fn serialize_clock_config_items(items: &[ClockConfigUpdateItem]) -> Value {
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

// ---------------------------------------------------------------------------
// Cloud HTTP helpers
// ---------------------------------------------------------------------------

async fn post_store_api(
    base_url: &str,
    command: &str,
    device_type: Option<&str>,
    device_id: Option<u64>,
    extra: Value,
) -> Result<Value, String> {
    let (cloud_type, resolved_id) = resolve_store_device(device_type, device_id);
    let url = format!(
        "{}/{}",
        base_url.trim_end_matches('/'),
        command.trim_start_matches('/')
    );
    let envelope = build_store_envelope(command, cloud_type, resolved_id, extra);
    let response = http_client(CLOUD_TIMEOUT)?
        .post(&url)
        .header("Content-Type", "application/json;charset=UTF-8")
        .json(&envelope)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Divoom store API: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Divoom store API returned HTTP {}",
            response.status()
        ));
    }

    let json: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse Divoom store API response: {}", e))?;

    check_astrotoo_response(json)
}

async fn get_store_categories_at(
    base_url: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    language: &str,
) -> Result<Vec<StoreCategory>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/StoreClockGetClassify",
        device_type,
        device_id,
        json!({
            "Language": language,
            "ClassifyList": [],
        }),
    )
    .await?;
    Ok(parse_store_categories(&checked))
}

async fn get_store_clocks_at(
    base_url: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    classify_id: u64,
    start_num: u32,
    end_num: u32,
    language: &str,
) -> Result<Vec<StoreClock>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/StoreClockGetListForAI",
        device_type,
        device_id,
        json!({
            "Language": language,
            "Flag": 0,
            "ClassifyId": classify_id,
            "StartNum": start_num,
            "EndNum": end_num,
            "ClockList": [],
        }),
    )
    .await?;
    Ok(parse_store_clocks(&checked))
}

async fn get_store_clock_detail_at(
    base_url: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    clock_id: u64,
) -> Result<StoreClockDetail, String> {
    let checked = post_store_api(
        base_url,
        "Device/GetClockInfoV3",
        device_type,
        device_id,
        json!({
            "ClockId": clock_id,
            "ParentItemId": 0,
            "ParentClockId": 0,
            "DeviceImageUrl": "",
            "ItemList": [],
        }),
    )
    .await?;
    Ok(parse_store_clock_detail(&checked, clock_id))
}

async fn get_clock_config_at(
    base_url: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    clock_id: u64,
    language: &str,
) -> Result<ClockConfig, String> {
    let checked = post_store_api(
        base_url,
        "Channel/GetClockConfig",
        device_type,
        device_id,
        json!({
            "ClockId": clock_id,
            "Language": language,
        }),
    )
    .await?;
    Ok(parse_clock_config(&checked, clock_id))
}

async fn get_sub_clocks_at(
    base_url: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    clock_type: i32,
    language: &str,
) -> Result<Vec<StoreClock>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/GetSubClockList",
        device_type,
        device_id,
        json!({
            "ClockType": clock_type,
            "StartNum": 1,
            "EndNum": 60,
            "Language": language,
        }),
    )
    .await?;
    Ok(parse_store_clocks(&checked))
}

async fn resolve_times_gate_target(
    cloud_base_url: &str,
    ip_address: &str,
    device_id: Option<u64>,
    lcd_independence: Option<u64>,
) -> Result<(u64, u64), String> {
    if let (Some(did), Some(indep)) = (
        device_id.filter(|&id| id > 0),
        lcd_independence.filter(|&id| id > 0),
    ) {
        return Ok((did, indep));
    }

    let info = if let Some(did) = device_id.filter(|&id| id > 0) {
        get_5lcd_info_at(cloud_base_url, did).await?
    } else {
        get_lcd_info_from(cloud_base_url, ip_address).await?
    };

    let indep = if info.lcd_independence > 0 {
        info.lcd_independence
    } else {
        info.independence_list
            .first()
            .map(|i| i.lcd_independence)
            .unwrap_or(0)
    };
    Ok((info.device_id, indep))
}

async fn select_times_gate_clock(
    cloud_base_url: &str,
    ip_address: &str,
    device_id: Option<u64>,
    lcd_independence: Option<u64>,
    lcd_index: u32,
    clock_id: u64,
) -> Result<(), String> {
    let (did, indep) =
        resolve_times_gate_target(cloud_base_url, ip_address, device_id, lcd_independence).await?;
    let payload = proto::set_clock_select_id(did, indep, lcd_index, clock_id);
    send_command(ip_address, &payload)
        .await
        .map_err(|e| format!("Failed to select dial: {}", e))?;
    crate::live_screen::forget(ip_address, lcd_index);
    crate::screen_state::set_dial(ip_address, lcd_index, clock_id);
    Ok(())
}

pub(crate) async fn select_clock_with_cloud(
    cloud_base_url: &str,
    ip_address: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    clock_id: u64,
    lcd_index: Option<u32>,
    lcd_independence: Option<u64>,
) -> Result<(), String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    match device_type.map(str::trim) {
        Some("AstroToo") => {
            crate::astrotoo_commands::select_astrotoo_clock(ip_address, device_id, clock_id).await
        }
        Some("Times Gate") => {
            select_times_gate_clock(
                cloud_base_url,
                ip_address,
                device_id,
                lcd_independence,
                lcd_index.unwrap_or(0),
                clock_id,
            )
            .await
        }
        _ => send_command(ip_address, &proto::set_simple_clock_select_id(clock_id))
            .await
            .map(|_| ())
            .map_err(|e| format!("Failed to select dial: {}", e)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn set_clock_config_with_cloud(
    store_base_url: &str,
    cloud_base_url: &str,
    ip_address: &str,
    device_id: Option<u64>,
    device_type: Option<&str>,
    clock_id: u64,
    items: &[ClockConfigUpdateItem],
    apply_on_device: bool,
    lcd_index: Option<u32>,
    lcd_independence: Option<u64>,
) -> Result<(), String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    let did = device_id
        .filter(|&id| id > 0)
        .ok_or_else(|| "DeviceId is required to save watchface settings".to_string())?;

    post_store_api(
        store_base_url,
        "Channel/SetClockConfig",
        device_type,
        Some(did),
        json!({
            "ClockId": clock_id,
            "ItemList": serialize_clock_config_items(items),
        }),
    )
    .await?;

    if apply_on_device && !ip_address.trim().is_empty() {
        match device_type.map(str::trim) {
            Some("AstroToo") => {
                crate::astrotoo_commands::apply_astrotoo_clock_config(ip_address, did, clock_id)
                    .await?;
            }
            Some("Times Gate") => {
                // Whole-device dials pass lcd_index = None and are saved in the cloud only
                // so they don't overwrite one of the five individual LCDs.
                if let Some(idx) = lcd_index {
                    select_times_gate_clock(
                        cloud_base_url,
                        ip_address,
                        Some(did),
                        lcd_independence,
                        idx,
                        clock_id,
                    )
                    .await?;
                }
            }
            _ => {
                send_command(ip_address, &proto::set_simple_clock_select_id(clock_id))
                    .await
                    .map_err(|e| format!("Failed to apply dial settings: {}", e))?;
            }
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_store_categories(
    device_id: Option<u64>,
    device_type: Option<String>,
    language: Option<String>,
) -> Result<Vec<StoreCategory>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_store_categories_at(CLOUD_CHINA_STORE_BASE, device_id, device_type.as_deref(), lang).await
}

#[tauri::command]
pub async fn get_store_clocks(
    device_id: Option<u64>,
    device_type: Option<String>,
    classify_id: u64,
    start_num: Option<u32>,
    end_num: Option<u32>,
    language: Option<String>,
) -> Result<Vec<StoreClock>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    let start = start_num.unwrap_or(1).max(1);
    let end = end_num.unwrap_or(48).max(start);
    get_store_clocks_at(
        CLOUD_CHINA_STORE_BASE,
        device_id,
        device_type.as_deref(),
        classify_id,
        start,
        end,
        lang,
    )
    .await
}

#[tauri::command]
pub async fn get_store_clock_detail(
    device_id: Option<u64>,
    device_type: Option<String>,
    clock_id: u64,
) -> Result<StoreClockDetail, String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    get_store_clock_detail_at(
        CLOUD_CHINA_STORE_BASE,
        device_id,
        device_type.as_deref(),
        clock_id,
    )
    .await
}

#[tauri::command]
pub async fn get_clock_config(
    device_id: Option<u64>,
    device_type: Option<String>,
    clock_id: u64,
    language: Option<String>,
) -> Result<ClockConfig, String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_clock_config_at(
        CLOUD_CHINA_STORE_BASE,
        device_id,
        device_type.as_deref(),
        clock_id,
        lang,
    )
    .await
}

#[tauri::command]
pub async fn get_sub_clocks(
    device_id: Option<u64>,
    device_type: Option<String>,
    clock_type: i32,
    language: Option<String>,
) -> Result<Vec<StoreClock>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_sub_clocks_at(
        CLOUD_CHINA_STORE_BASE,
        device_id,
        device_type.as_deref(),
        clock_type,
        lang,
    )
    .await
}

#[tauri::command]
pub async fn select_clock(
    ip_address: String,
    device_id: Option<u64>,
    device_type: Option<String>,
    clock_id: u64,
    lcd_index: Option<u32>,
    lcd_independence: Option<u64>,
) -> Result<(), String> {
    select_clock_with_cloud(
        CLOUD_BASE_URL,
        &ip_address,
        device_id,
        device_type.as_deref(),
        clock_id,
        lcd_index,
        lcd_independence,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_clock_config(
    ip_address: String,
    device_id: Option<u64>,
    device_type: Option<String>,
    clock_id: u64,
    items: Vec<ClockConfigUpdateItem>,
    apply_on_device: Option<bool>,
    lcd_index: Option<u32>,
    lcd_independence: Option<u64>,
) -> Result<(), String> {
    set_clock_config_with_cloud(
        CLOUD_CHINA_STORE_BASE,
        CLOUD_BASE_URL,
        &ip_address,
        device_id,
        device_type.as_deref(),
        clock_id,
        &items,
        apply_on_device.unwrap_or(true),
        lcd_index,
        lcd_independence,
    )
    .await
}

/// Returns the currently active `ClockId` on a single-screen LAN device via
/// `Channel/GetClockInfo`. Returns `Ok(None)` when the device requires a
/// `LocalToken` or does not report a valid `ClockId`.
#[tauri::command]
pub async fn get_active_clock_id(ip_address: String) -> Result<Option<u64>, String> {
    let reply = send_command(&ip_address, &proto::get_clock_info()).await?;
    if proto::is_token_error(&reply) {
        return Ok(None);
    }
    Ok(reply.get("ClockId").and_then(value_to_u64).filter(|&id| id > 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divoom_api::tests::host;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn resolve_store_device_maps_family_and_fallback() {
        assert_eq!(
            resolve_store_device(Some("AstroToo"), None),
            ("AstroToo", DEFAULT_ASTROTOO_CATALOG_DEVICE_ID)
        );
        assert_eq!(
            resolve_store_device(Some("AstroToo"), Some(12345)),
            ("AstroToo", 12345)
        );
        assert_eq!(
            resolve_store_device(Some("Times Gate"), None),
            ("LCD", DEFAULT_TIMES_GATE_CATALOG_DEVICE_ID)
        );
        assert_eq!(
            resolve_store_device(Some("Pixoo 64"), None),
            ("LCD", DEFAULT_PIXOO_CATALOG_DEVICE_ID)
        );
        assert_eq!(
            resolve_store_device(None, Some(0)),
            ("LCD", DEFAULT_PIXOO_CATALOG_DEVICE_ID)
        );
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
    fn parse_and_serialize_clock_config_with_show_by() {
        let raw = json!({
            "ReturnCode": 0,
            "ItemList": [
                {
                    "ItemType": 6,
                    "ItemId": "DispId",
                    "ItemName": "Display options",
                    "ItemValue": "",
                    "ItemValueName": "",
                    "Invisible": 0
                },
                {
                    "ItemType": 2,
                    "ItemId": "SelectSwitchID1",
                    "ItemName": "ROW #1",
                    "ItemValue": 1,
                    "ItemValueName": "",
                    "Invisible": 0
                },
                {
                    "ItemType": 8,
                    "ItemId": "IEXStockSearchID1",
                    "ItemName": "Stock name",
                    "ItemValue": "AAPL",
                    "ItemValueName": "Apple Inc",
                    "ShowByOtherItemId": "SelectSwitchID1",
                    "ShowByOtherItemValue": "1"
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
        let cfg = parse_clock_config(&raw, 196);
        assert_eq!(cfg.clock_id, 196);
        assert_eq!(cfg.items.len(), 4);
        assert_eq!(cfg.items[1].item_value, "1");
        assert_eq!(cfg.items[2].show_by_other_item_id, "SelectSwitchID1");
        assert_eq!(cfg.items[2].show_by_other_item_value, "1");
        assert_eq!(cfg.items[3].selection_ids, vec!["1", "8"]);
        assert_eq!(cfg.items[3].selection_names, vec!["Jan", "Aug"]);

        let updates = vec![ClockConfigUpdateItem {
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

    #[tokio::test]
    async fn store_catalogue_commands_parse_responses() {
        let store = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/StoreClockGetClassify"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClassifyList": [{ "ClassifyId": 4, "ClassifyName": "Classic", "FileId": "group1/c.png" }]
            })))
            .mount(&store)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/StoreClockGetListForAI"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockList": [{ "ClockId": 2214, "ClockName": "Minimalist Time", "ImagePixelId": "group1/m.webp" }]
            })))
            .mount(&store)
            .await;
        Mock::given(method("POST"))
            .and(path("/Device/GetClockInfoV3"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 2214,
                "NameEn": "Minimalist Time",
                "AppImageUrl": "group1/m.webp",
                "DeviceImageUrl": "group1/bg.png",
                "ItemList": [{ "disp": 4, "font": 6, "size": 96, "x": 10, "y": 20, "w": 200, "h": 80, "alig": 3 }]
            })))
            .mount(&store)
            .await;

        let cats = get_store_categories_at(&store.uri(), None, Some("AstroToo"), "en")
            .await
            .unwrap();
        assert_eq!(cats.len(), 1);
        assert_eq!(cats[0].classify_id, 4);

        let clocks = get_store_clocks_at(&store.uri(), None, Some("Times Gate"), 4, 1, 48, "en")
            .await
            .unwrap();
        assert_eq!(clocks.len(), 1);
        assert_eq!(clocks[0].clock_id, 2214);
        assert_eq!(clocks[0].preview_url, "https://f.divoom-gz.com/group1/m.webp");

        let detail = get_store_clock_detail_at(&store.uri(), None, Some("Pixoo 64"), 2214)
            .await
            .unwrap();
        assert_eq!(detail.name, "Minimalist Time");
        assert_eq!(detail.items.len(), 1);

        let reqs = store.received_requests().await.unwrap();
        let b0: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        let b1: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        let b2: Value = serde_json::from_slice(&reqs[2].body).unwrap();
        assert_eq!(b0["DeviceType"], "AstroToo");
        assert_eq!(b1["DeviceType"], "LCD");
        assert_eq!(b1["DeviceId"], DEFAULT_TIMES_GATE_CATALOG_DEVICE_ID);
        assert_eq!(b2["DeviceType"], "LCD");
        assert_eq!(b2["DeviceId"], DEFAULT_PIXOO_CATALOG_DEVICE_ID);
    }

    #[tokio::test]
    async fn select_clock_routes_by_device_type() {
        let unused_cloud = MockServer::start().await;

        // 1. AstroToo -> port 9000 /divoom_api
        let astro = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .expect(1)
            .mount(&astro)
            .await;
        select_clock_with_cloud(
            &unused_cloud.uri(),
            &host(&astro),
            Some(300396998),
            Some("AstroToo"),
            2214,
            None,
            None,
        )
        .await
        .unwrap();

        // 2. Times Gate with provided DeviceId + LcdIndependence
        let tg = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(1)
            .mount(&tg)
            .await;
        select_clock_with_cloud(
            &unused_cloud.uri(),
            &host(&tg),
            Some(300340539),
            Some("Times Gate"),
            108,
            Some(2),
            Some(692669),
        )
        .await
        .unwrap();
        let tg_body: Value =
            serde_json::from_slice(&tg.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!(tg_body["Command"], "Channel/SetClockSelectId");
        assert_eq!(tg_body["DeviceId"], 300340539);
        assert_eq!(tg_body["LcdIndependence"], 692669);
        assert_eq!(tg_body["LcdIndex"], 2);
        assert_eq!(tg_body["ClockId"], 108);

        // 3. Times Gate resolving LcdIndependence from cloud
        let cloud = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/Get5LcdInfoV2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "LcdIndependence": 777,
                "LcdIndependenceList": []
            })))
            .expect(1)
            .mount(&cloud)
            .await;
        let tg2 = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(1)
            .mount(&tg2)
            .await;
        select_clock_with_cloud(
            &cloud.uri(),
            &host(&tg2),
            Some(300340539),
            Some("Times Gate"),
            137,
            Some(1),
            None,
        )
        .await
        .unwrap();
        let tg2_body: Value =
            serde_json::from_slice(&tg2.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!(tg2_body["LcdIndependence"], 777);
        assert_eq!(tg2_body["LcdIndex"], 1);
        assert_eq!(tg2_body["ClockId"], 137);

        // 4. Pixoo 64 -> simple ClockId only
        let pixoo = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(1)
            .mount(&pixoo)
            .await;
        select_clock_with_cloud(
            &unused_cloud.uri(),
            &host(&pixoo),
            Some(300067890),
            Some("Pixoo 64"),
            196,
            None,
            None,
        )
        .await
        .unwrap();
        let pixoo_body: Value =
            serde_json::from_slice(&pixoo.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!(
            pixoo_body,
            json!({ "Command": "Channel/SetClockSelectId", "ClockId": 196 })
        );
    }

    #[tokio::test]
    async fn clock_config_and_sub_clocks_commands_work_for_all_devices() {
        let store = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetClockConfig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ItemList": [
                    { "ItemType": 8, "ItemId": "WorldTimeSearch1", "ItemName": "Time zone", "ItemValue": "MSK-3#Moscow#", "ItemValueName": "Moscow" }
                ]
            })))
            .mount(&store)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetSubClockList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockList": [{ "ClockId": 1737, "ClockName": "Cyber Currency", "ImagePixelId": "group1/cc.webp" }]
            })))
            .mount(&store)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/SetClockConfig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .mount(&store)
            .await;

        let astro = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .expect(2)
            .mount(&astro)
            .await;

        let cfg = get_clock_config_at(&store.uri(), Some(300396998), Some("AstroToo"), 1736, "en")
            .await
            .unwrap();
        assert_eq!(cfg.items.len(), 1);
        assert_eq!(cfg.items[0].item_id, "WorldTimeSearch1");

        let subs = get_sub_clocks_at(&store.uri(), Some(300396998), Some("AstroToo"), 1012, "en")
            .await
            .unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].clock_id, 1737);

        let updates = vec![ClockConfigUpdateItem {
            item_type: 8,
            item_id: "WorldTimeSearch1".into(),
            item_value: "MSK-3#Moscow#".into(),
            item_value_name: "Moscow".into(),
        }];

        // AstroToo: SetClockConfig + SetClockSelectId on port 9000
        set_clock_config_with_cloud(
            &store.uri(),
            &store.uri(),
            &host(&astro),
            Some(300396998),
            Some("AstroToo"),
            1736,
            &updates,
            true,
            None,
            None,
        )
        .await
        .unwrap();
        let lan_reqs = astro.received_requests().await.unwrap();
        assert_eq!(lan_reqs.len(), 2);
        let first: Value = serde_json::from_slice(&lan_reqs[0].body).unwrap();
        let second: Value = serde_json::from_slice(&lan_reqs[1].body).unwrap();
        assert_eq!(first["Command"], "Channel/SetClockConfig");
        assert_eq!(second["Command"], "Channel/SetClockSelectId");
        assert_eq!(second["ClockId"], 1736);

        // Times Gate without lcd_index: saves to cloud only, no LAN write
        let tg = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(0)
            .mount(&tg)
            .await;
        set_clock_config_with_cloud(
            &store.uri(),
            &store.uri(),
            &host(&tg),
            Some(300340539),
            Some("Times Gate"),
            1470,
            &updates,
            true,
            None,
            Some(692669),
        )
        .await
        .unwrap();

        // Times Gate with lcd_index: re-selects on that LCD
        let tg2 = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(1)
            .mount(&tg2)
            .await;
        set_clock_config_with_cloud(
            &store.uri(),
            &store.uri(),
            &host(&tg2),
            Some(300340539),
            Some("Times Gate"),
            196,
            &updates,
            true,
            Some(3),
            Some(692669),
        )
        .await
        .unwrap();

        // Pixoo 64: sends simple SetClockSelectId
        let pixoo = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .expect(1)
            .mount(&pixoo)
            .await;
        set_clock_config_with_cloud(
            &store.uri(),
            &store.uri(),
            &host(&pixoo),
            Some(300067890),
            Some("Pixoo 64"),
            196,
            &updates,
            true,
            None,
            None,
        )
        .await
        .unwrap();

        // Missing DeviceId fails
        let err = set_clock_config_with_cloud(
            &store.uri(),
            &store.uri(),
            &host(&astro),
            None,
            Some("AstroToo"),
            1736,
            &updates,
            false,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(err.contains("DeviceId"), "{err}");
    }

    #[tokio::test]
    async fn get_active_clock_id_handles_normal_token_error_and_zero() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "error_code": 0,
                "ClockId": 108
            })))
            .mount(&s)
            .await;
        assert_eq!(get_active_clock_id(host(&s)).await.unwrap(), Some(108));

        let s_tok = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "error_code": "DeviceToken is err"
            })))
            .mount(&s_tok)
            .await;
        assert_eq!(get_active_clock_id(host(&s_tok)).await.unwrap(), None);

        let s_zero = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "error_code": 0,
                "ClockId": 0
            })))
            .mount(&s_zero)
            .await;
        assert_eq!(get_active_clock_id(host(&s_zero)).await.unwrap(), None);
    }
}
