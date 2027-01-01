//! HTTP transport and Tauri commands for Divoom **AstroToo** (port 9000).
//! Protocol builders, parsers, JPEG 4:2:0 encoding, and multipart framing live
//! in `astrotoo_protocol.rs`.

use std::io::Cursor;
use std::time::Duration;

use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Value};

use crate::astrotoo_protocol::{
    astrotoo_url, build_envelope, build_multipart_body, check_astrotoo_response,
    encode_astrotoo_jpeg, ensure_item_ids, extract_clock_id, parse_capabilities,
    parse_clock_config, parse_clock_info, parse_device_clock_list, parse_font_list,
    parse_share_result, parse_store_categories, parse_store_clock_detail, parse_store_clocks,
    remap_unavailable_fonts, serialize_clock_config_items, truncate_utf8, AstroTooCapabilities,
    AstroTooClockConfig, AstroTooClockConfigUpdateItem, AstroTooClockInfo, AstroTooClockItem,
    AstroTooDeviceClock, AstroTooFont, AstroTooShareResult, AstroTooStoreCategory,
    AstroTooStoreClock, AstroTooStoreClockDetail, BOUNDARY_ASSET, BOUNDARY_CREATE, BOUNDARY_PATCH,
    CLOUD_CHINA_REVIEW_BASE, CLOUD_CHINA_STORE_BASE, DEFAULT_CATALOG_DEVICE_ID,
};

const JSON_TIMEOUT: Duration = Duration::from_secs(10);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const CLOUD_TIMEOUT: Duration = Duration::from_secs(10);

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))
}

async fn post_divoom_api(
    ip: &str,
    command: &str,
    device_id: Option<u64>,
    extra: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let envelope = build_envelope(command, device_id, extra);
    let url = astrotoo_url(ip, "/divoom_api");
    let response = http_client(timeout)?
        .post(&url)
        .header("Content-Type", "application/json;charset=UTF-8")
        .json(&envelope)
        .send()
        .await
        .map_err(|e| format!("Failed to reach AstroToo at {}: {}", url, e))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        return Err(format!("AstroToo HTTP {}: {}", status, text));
    }

    let json: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse AstroToo response: {}", e))?;

    check_astrotoo_response(json)
}

async fn post_multipart(
    ip: &str,
    path: &str,
    meta: &Value,
    file_bytes: &[u8],
    filename: &str,
    boundary: &str,
) -> Result<Value, String> {
    let meta_bytes = serde_json::to_vec(meta)
        .map_err(|e| format!("Failed to serialize AstroToo metadata: {}", e))?;
    let (body, content_type) = build_multipart_body(&meta_bytes, file_bytes, filename, boundary);
    let url = astrotoo_url(ip, path);
    let content_len = body.len();

    let response = http_client(UPLOAD_TIMEOUT)?
        .post(&url)
        .header("Content-Type", content_type)
        .header("Content-Length", content_len.to_string())
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Failed to upload to AstroToo at {}: {}", url, e))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        return Err(format!("AstroToo HTTP {}: {}", status, text));
    }

    let json: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse AstroToo response: {}", e))?;

    check_astrotoo_response(json)
}

/// Probes an AstroToo on port 9000 using `Device/GetLocalClockInfo`.
/// Returns `true` if the device replies with HTTP 2xx JSON containing `ReturnCode`.
pub async fn probe_astrotoo(ip: &str, timeout: Duration) -> bool {
    let envelope = build_envelope(
        "Device/GetLocalClockInfo",
        None,
        json!({ "UseCurrentDisplayClock": true }),
    );
    let url = astrotoo_url(ip, "/divoom_api");
    let Ok(client) = http_client(timeout) else {
        return false;
    };
    let Ok(response) = client
        .post(&url)
        .header("Content-Type", "application/json;charset=UTF-8")
        .json(&envelope)
        .send()
        .await
    else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    response
        .json::<Value>()
        .await
        .ok()
        .and_then(|v| v.get("ReturnCode").map(|_| ()))
        .is_some()
}

fn decode_raw_data_url(data: &str) -> Result<(Vec<u8>, Option<String>), String> {
    if let Some((prefix, b64)) = data.split_once(";base64,") {
        let mime = prefix.strip_prefix("data:").map(|m| m.trim().to_string());
        let bytes = general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|e| format!("Invalid base64 data: {}", e))?;
        Ok((bytes, mime))
    } else {
        let bytes = general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|e| format!("Invalid base64 data: {}", e))?;
        Ok((bytes, None))
    }
}

fn extract_uploaded_asset_ref(json: &Value) -> Option<String> {
    let candidates = [
        json.get("AssetPath"),
        json.get("LocalPath"),
        json.get("Path"),
        json.get("Url"),
        json.get("assetPath"),
        json.get("localPath"),
        json.pointer("/ReturnData/AssetPath"),
        json.pointer("/ReturnData/LocalPath"),
        json.pointer("/ReturnData/Path"),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(s) = c.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    None
}

async fn try_fetch_device_fonts(ip: &str, device_id: Option<u64>) -> Vec<AstroTooFont> {
    post_divoom_api(
        ip,
        "Device/GetLocalFontList",
        device_id,
        json!({}),
        JSON_TIMEOUT,
    )
    .await
    .map(|v| parse_font_list(&v))
    .unwrap_or_default()
}

async fn get_device_clocks_at(
    base_url: &str,
    device_id: u64,
) -> Result<Vec<AstroTooDeviceClock>, String> {
    let url = format!(
        "{}/Channel/GetDeviceClockInfo",
        base_url.trim_end_matches('/')
    );
    let envelope = build_envelope("Channel/GetDeviceClockInfo", Some(device_id), json!({}));
    let response = http_client(CLOUD_TIMEOUT)?
        .post(&url)
        .header("Content-Type", "application/json;charset=UTF-8")
        .json(&envelope)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Divoom review API: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Divoom review API returned HTTP {}", response.status()));
    }

    let json: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse Divoom review API response: {}", e))?;

    let checked = check_astrotoo_response(json)?;
    Ok(parse_device_clock_list(&checked))
}

async fn post_store_api(
    base_url: &str,
    command: &str,
    device_id: Option<u64>,
    extra: Value,
) -> Result<Value, String> {
    let resolved_id = device_id
        .filter(|&id| id > 0)
        .unwrap_or(DEFAULT_CATALOG_DEVICE_ID);
    let url = format!("{}/{}", base_url.trim_end_matches('/'), command.trim_start_matches('/'));
    let envelope = build_envelope(command, Some(resolved_id), extra);
    let response = http_client(CLOUD_TIMEOUT)?
        .post(&url)
        .header("Content-Type", "application/json;charset=UTF-8")
        .json(&envelope)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Divoom store API: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Divoom store API returned HTTP {}", response.status()));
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
    language: &str,
) -> Result<Vec<AstroTooStoreCategory>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/StoreClockGetClassify",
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
    classify_id: u64,
    start_num: u32,
    end_num: u32,
    language: &str,
) -> Result<Vec<AstroTooStoreClock>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/StoreClockGetListForAI",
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
    clock_id: u64,
) -> Result<AstroTooStoreClockDetail, String> {
    let checked = post_store_api(
        base_url,
        "Device/GetClockInfoV3",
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
    clock_id: u64,
    language: &str,
) -> Result<AstroTooClockConfig, String> {
    let checked = post_store_api(
        base_url,
        "Channel/GetClockConfig",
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
    clock_type: i32,
    language: &str,
) -> Result<Vec<AstroTooStoreClock>, String> {
    let checked = post_store_api(
        base_url,
        "Channel/GetSubClockList",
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

async fn set_clock_config_at(
    cloud_base_url: &str,
    ip_address: &str,
    device_id: Option<u64>,
    clock_id: u64,
    items: &[AstroTooClockConfigUpdateItem],
    apply_on_device: bool,
) -> Result<(), String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    let did = device_id
        .filter(|&id| id > 0)
        .ok_or_else(|| "DeviceId is required to save watchface settings".to_string())?;

    post_store_api(
        cloud_base_url,
        "Channel/SetClockConfig",
        Some(did),
        json!({
            "ClockId": clock_id,
            "ItemList": serialize_clock_config_items(items),
        }),
    )
    .await?;

    if apply_on_device && !ip_address.trim().is_empty() {
        // Notify AstroToo firmware best-effort, then re-select the clock so it
        // clears its cache and pulls the updated widget parameters right away.
        let _ = post_divoom_api(
            ip_address,
            "Channel/SetClockConfig",
            Some(did),
            json!({ "ClockId": clock_id }),
            JSON_TIMEOUT,
        )
        .await;
        post_divoom_api(
            ip_address,
            "Channel/SetClockSelectId",
            Some(did),
            json!({ "ClockId": clock_id }),
            JSON_TIMEOUT,
        )
        .await?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn astrotoo_get_capabilities(
    ip_address: String,
    device_id: Option<u64>,
) -> Result<AstroTooCapabilities, String> {
    match post_divoom_api(
        &ip_address,
        "Device/GetLanCapabilities",
        device_id,
        json!({}),
        JSON_TIMEOUT,
    )
    .await
    {
        Ok(json) => Ok(parse_capabilities(&json)),
        // Older firmware without GetLanCapabilities replies with a non-zero ReturnCode;
        // surface false flags rather than failing hard. Transport/HTTP errors still fail.
        Err(err) if !err.starts_with("Failed to reach AstroToo") && !err.starts_with("AstroToo HTTP") => {
            Ok(AstroTooCapabilities {
                supports_clock_share: false,
                supports_separate_clock_previews: false,
            })
        }
        Err(err) => Err(err),
    }
}

#[tauri::command]
pub async fn astrotoo_get_clock_info(
    ip_address: String,
    device_id: Option<u64>,
    clock_id: Option<u64>,
) -> Result<AstroTooClockInfo, String> {
    let extra = match clock_id {
        Some(id) if id > 0 => json!({ "ClockId": id }),
        _ => json!({ "UseCurrentDisplayClock": true }),
    };
    let json = post_divoom_api(
        &ip_address,
        "Device/GetLocalClockInfo",
        device_id,
        extra,
        JSON_TIMEOUT,
    )
    .await?;
    Ok(parse_clock_info(&json))
}

#[tauri::command]
pub async fn astrotoo_get_screen_snapshot(
    ip_address: String,
    device_id: Option<u64>,
) -> Result<String, String> {
    let meta = post_divoom_api(
        &ip_address,
        "Device/GetScreenSnapshot",
        device_id,
        json!({}),
        JSON_TIMEOUT,
    )
    .await?;

    let snapshot_path = meta
        .get("snapShotPath")
        .or_else(|| meta.get("snapshotPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "AstroToo snapshot response missing snapShotPath".to_string())?;

    let url = if snapshot_path.starts_with("http://") || snapshot_path.starts_with("https://") {
        snapshot_path.to_string()
    } else {
        astrotoo_url(&ip_address, snapshot_path)
    };

    let response = http_client(JSON_TIMEOUT)?
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch AstroToo snapshot: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("AstroToo snapshot HTTP {}", response.status()));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read AstroToo snapshot bytes: {}", e))?;

    let png_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode AstroToo snapshot: {}", e))?;
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageOutputFormat::Png)
            .map_err(|e| format!("Failed to encode AstroToo snapshot PNG: {}", e))?;
        Ok(out.into_inner())
    })
    .await
    .map_err(|e| format!("Snapshot processing task failed: {}", e))??;

    Ok(format!(
        "data:image/png;base64,{}",
        general_purpose::STANDARD.encode(&png_bytes)
    ))
}

#[tauri::command]
pub async fn astrotoo_select_clock(
    ip_address: String,
    device_id: Option<u64>,
    clock_id: u64,
) -> Result<(), String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    post_divoom_api(
        &ip_address,
        "Channel/SetClockSelectId",
        device_id,
        json!({ "ClockId": clock_id }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

#[tauri::command]
pub async fn astrotoo_get_fonts(
    ip_address: String,
    device_id: Option<u64>,
) -> Result<Vec<AstroTooFont>, String> {
    let json = post_divoom_api(
        &ip_address,
        "Device/GetLocalFontList",
        device_id,
        json!({}),
        JSON_TIMEOUT,
    )
    .await?;
    Ok(parse_font_list(&json))
}

#[tauri::command]
pub async fn astrotoo_get_device_clocks(device_id: u64) -> Result<Vec<AstroTooDeviceClock>, String> {
    if device_id == 0 {
        return Err("DeviceId is required".to_string());
    }
    get_device_clocks_at(CLOUD_CHINA_REVIEW_BASE, device_id).await
}

#[tauri::command]
pub async fn astrotoo_get_store_categories(
    device_id: Option<u64>,
    language: Option<String>,
) -> Result<Vec<AstroTooStoreCategory>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_store_categories_at(CLOUD_CHINA_STORE_BASE, device_id, lang).await
}

#[tauri::command]
pub async fn astrotoo_get_store_clocks(
    device_id: Option<u64>,
    classify_id: u64,
    start_num: Option<u32>,
    end_num: Option<u32>,
    language: Option<String>,
) -> Result<Vec<AstroTooStoreClock>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    let start = start_num.unwrap_or(1).max(1);
    let end = end_num.unwrap_or(48).max(start);
    get_store_clocks_at(CLOUD_CHINA_STORE_BASE, device_id, classify_id, start, end, lang).await
}

#[tauri::command]
pub async fn astrotoo_get_store_clock_detail(
    device_id: Option<u64>,
    clock_id: u64,
) -> Result<AstroTooStoreClockDetail, String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    get_store_clock_detail_at(CLOUD_CHINA_STORE_BASE, device_id, clock_id).await
}

#[tauri::command]
pub async fn astrotoo_get_clock_config(
    device_id: Option<u64>,
    clock_id: u64,
    language: Option<String>,
) -> Result<AstroTooClockConfig, String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_clock_config_at(CLOUD_CHINA_STORE_BASE, device_id, clock_id, lang).await
}

#[tauri::command]
pub async fn astrotoo_get_sub_clocks(
    device_id: Option<u64>,
    clock_type: i32,
    language: Option<String>,
) -> Result<Vec<AstroTooStoreClock>, String> {
    let lang = language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("en");
    get_sub_clocks_at(CLOUD_CHINA_STORE_BASE, device_id, clock_type, lang).await
}

#[tauri::command]
pub async fn astrotoo_set_clock_config(
    ip_address: String,
    device_id: Option<u64>,
    clock_id: u64,
    items: Vec<AstroTooClockConfigUpdateItem>,
    apply_on_device: Option<bool>,
) -> Result<(), String> {
    set_clock_config_at(
        CLOUD_CHINA_STORE_BASE,
        &ip_address,
        device_id,
        clock_id,
        &items,
        apply_on_device.unwrap_or(true),
    )
    .await
}

#[tauri::command]
pub async fn astrotoo_create_watchface(
    ip_address: String,
    device_id: Option<u64>,
    clock_name: String,
    background_data: String,
    mut items: Vec<AstroTooClockItem>,
) -> Result<u64, String> {
    let clean_name = truncate_utf8(clock_name.trim(), 63).to_string();
    if clean_name.is_empty() {
        return Err("Watchface name cannot be empty".to_string());
    }

    let bg_img = crate::draw_commands::decode_base64_image(&background_data)?;
    let jpeg_bytes = tokio::task::spawn_blocking(move || encode_astrotoo_jpeg(&bg_img))
        .await
        .map_err(|e| format!("JPEG encoding task failed: {}", e))??;

    let device_fonts = try_fetch_device_fonts(&ip_address, device_id).await;
    remap_unavailable_fonts(&mut items, &device_fonts);
    let item_id_list = ensure_item_ids(&mut items);

    let meta = build_envelope(
        "Device/CreateLocalClock",
        device_id,
        json!({
            "DialAssets": "image",
            "ClockName": clean_name,
            "NameCn": clean_name,
            "NameEn": clean_name,
            "ClockId": 0,
            "ItemList": items,
            "ItemIdList": item_id_list,
        }),
    );

    let resp = post_multipart(
        &ip_address,
        "/create_local_clock",
        &meta,
        &jpeg_bytes,
        "clock_bg.jpg",
        BOUNDARY_CREATE,
    )
    .await?;

    extract_clock_id(&resp).ok_or_else(|| {
        "CreateLocalClock succeeded, but response did not include a valid ClockId".to_string()
    })
}

#[tauri::command]
pub async fn astrotoo_patch_watchface(
    ip_address: String,
    device_id: Option<u64>,
    clock_id: u64,
    clock_name: Option<String>,
    background_data: Option<String>,
    mut items: Vec<AstroTooClockItem>,
) -> Result<(), String> {
    let device_fonts = try_fetch_device_fonts(&ip_address, device_id).await;
    remap_unavailable_fonts(&mut items, &device_fonts);
    let item_id_list = ensure_item_ids(&mut items);

    let mut extra = serde_json::Map::new();
    if clock_id > 0 {
        extra.insert("ClockId".to_string(), json!(clock_id));
    } else {
        extra.insert("UseCurrentDisplayClock".to_string(), json!(true));
    }
    if let Some(name) = clock_name.map(|n| truncate_utf8(n.trim(), 63).to_string()) {
        if !name.is_empty() {
            extra.insert("ClockName".to_string(), json!(name));
        }
    }
    extra.insert("ItemList".to_string(), json!(items));
    extra.insert("ItemIdList".to_string(), json!(item_id_list));

    if let Some(bg_data) = background_data.filter(|s| !s.trim().is_empty()) {
        let bg_img = crate::draw_commands::decode_base64_image(&bg_data)?;
        let jpeg_bytes = tokio::task::spawn_blocking(move || encode_astrotoo_jpeg(&bg_img))
            .await
            .map_err(|e| format!("JPEG encoding task failed: {}", e))??;

        extra.insert("DialAssets".to_string(), json!("image"));
        let meta = build_envelope("Device/PatchLocalClockInfo", device_id, Value::Object(extra));
        post_multipart(
            &ip_address,
            "/patch_local_clock",
            &meta,
            &jpeg_bytes,
            "clock_bg.jpg",
            BOUNDARY_PATCH,
        )
        .await
        .map(|_| ())
    } else {
        post_divoom_api(
            &ip_address,
            "Device/PatchLocalClockInfo",
            device_id,
            Value::Object(extra),
            JSON_TIMEOUT,
        )
        .await
        .map(|_| ())
    }
}

#[tauri::command]
pub async fn astrotoo_share_watchface(
    ip_address: String,
    device_id: Option<u64>,
    clock_id: u64,
    clock_name: String,
    preview_data: Option<String>,
    share_to_others: bool,
    classify_id: Option<u64>,
    message_info: String,
) -> Result<AstroTooShareResult, String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0 to upload".to_string());
    }
    let caps = astrotoo_get_capabilities(ip_address.clone(), device_id).await?;
    if !caps.supports_clock_share {
        return Err("Device firmware does not support watchface cloud upload (SupportsClockShare is false)".to_string());
    }

    let clean_name = truncate_utf8(clock_name.trim(), 63).to_string();

    if let Some(preview) = preview_data.filter(|s| !s.trim().is_empty()) {
        let (bytes, mime) = decode_raw_data_url(&preview)?;
        let filename = match mime.as_deref() {
            Some("image/jpeg") | Some("image/jpg") => "app-preview.jpg",
            _ => "app-preview.webp",
        };
        let upload_meta = build_envelope("Device/UploadLocalAsset", device_id, json!({}));
        let upload_resp = post_multipart(
            &ip_address,
            "/upload_local_asset",
            &upload_meta,
            &bytes,
            filename,
            BOUNDARY_ASSET,
        )
        .await?;

        if let Some(asset_ref) = extract_uploaded_asset_ref(&upload_resp) {
            let mut patch_extra = json!({
                "ClockId": clock_id,
                "PreviewImage": asset_ref,
            });
            if !clean_name.is_empty() {
                patch_extra["ClockName"] = json!(clean_name);
            }
            post_divoom_api(
                &ip_address,
                "Device/PatchLocalClockInfo",
                device_id,
                patch_extra,
                JSON_TIMEOUT,
            )
            .await?;
        }
    }

    let mut share_extra = json!({
        "ClockId": clock_id,
        "ShareToOthers": share_to_others,
        "MessageInfo": truncate_utf8(message_info.trim(), 500),
    });
    if let Some(cid) = classify_id.filter(|&c| c > 0) {
        share_extra["ClassifyId"] = json!(cid);
    }

    let resp = post_divoom_api(
        &ip_address,
        "Device/ShareLocalClock",
        device_id,
        share_extra,
        UPLOAD_TIMEOUT,
    )
    .await?;

    Ok(parse_share_result(&resp, clock_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::astrotoo_protocol::inspect_device_jpeg;
    use crate::divoom_api::tests::host;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_png_data_url(w: u32, h: u32) -> String {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([30, 80, 140]));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageOutputFormat::Png).unwrap();
        format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(out.into_inner())
        )
    }

    #[tokio::test]
    async fn probe_astrotoo_checks_return_code() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 100
            })))
            .mount(&s)
            .await;
        assert!(probe_astrotoo(&host(&s), Duration::from_secs(2)).await);

        let bad = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
            .mount(&bad)
            .await;
        assert!(!probe_astrotoo(&host(&bad), Duration::from_secs(2)).await);

        assert!(!probe_astrotoo("127.0.0.1:9", Duration::from_millis(200)).await);
    }

    #[tokio::test]
    async fn get_clock_info_and_select_clock_work() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 42,
                "ClockName": "Test Face",
                "ItemList": [{ "item_id": "t1", "disp": 4, "font": 6, "size": 80, "x": 10, "y": 20, "w": 200, "h": 90, "alig": 3 }]
            })))
            .mount(&s)
            .await;

        let info = astrotoo_get_clock_info(host(&s), Some(300396998), None)
            .await
            .unwrap();
        assert_eq!(info.clock_id, 42);
        assert_eq!(info.clock_name, "Test Face");
        assert_eq!(info.items.len(), 1);

        astrotoo_select_clock(host(&s), Some(300396998), 42)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn get_screen_snapshot_fetches_bmp_and_returns_png_data_url() {
        let s = MockServer::start().await;
        let bmp_img = image::RgbImage::from_pixel(16, 16, image::Rgb([200, 10, 50]));
        let mut bmp_bytes = Cursor::new(Vec::new());
        bmp_img
            .write_to(&mut bmp_bytes, image::ImageOutputFormat::Bmp)
            .unwrap();

        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "snapShotPath": "/snapshot.bmp"
            })))
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path("/snapshot.bmp"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bmp_bytes.into_inner()))
            .mount(&s)
            .await;

        let data_url = astrotoo_get_screen_snapshot(host(&s), Some(300396998))
            .await
            .unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"));
        let b64 = data_url.strip_prefix("data:image/png;base64,").unwrap();
        let png = general_purpose::STANDARD.decode(b64).unwrap();
        let decoded = image::load_from_memory(&png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (16, 16));
    }

    #[tokio::test]
    async fn get_fonts_and_device_clocks_parse_lists() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "FontList": [{ "id": 6, "type": 1, "name": "OPPOSans Heavy", "AvailableLocally": true }]
            })))
            .mount(&s)
            .await;
        let fonts = astrotoo_get_fonts(host(&s), Some(1)).await.unwrap();
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].id, 6);
        assert!(fonts[0].available_locally);

        let cloud = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetDeviceClockInfo"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockList": [{ "ClockId": 9001, "Status": 3, "ClockName": "Published Face" }]
            })))
            .mount(&cloud)
            .await;
        let clocks = get_device_clocks_at(&cloud.uri(), 300396998).await.unwrap();
        assert_eq!(clocks.len(), 1);
        assert_eq!(clocks[0].clock_id, 9001);
        assert_eq!(clocks[0].status, Some(3));
    }

    #[tokio::test]
    async fn create_watchface_sends_valid_multipart_420_jpeg() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "FontList": [{ "id": 6, "type": 1, "name": "Heavy", "AvailableLocally": true }]
            })))
            .mount(&s)
            .await;
        Mock::given(method("POST"))
            .and(path("/create_local_clock"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 60123
            })))
            .expect(1)
            .mount(&s)
            .await;

        let item: AstroTooClockItem = serde_json::from_value(json!({ "disp": 4, "font": 6 })).unwrap();
        let created_id = astrotoo_create_watchface(
            host(&s),
            Some(300396998),
            "New Watch".into(),
            test_png_data_url(100, 100),
            vec![item],
        )
        .await
        .unwrap();
        assert_eq!(created_id, 60123);

        let reqs = s.received_requests().await.unwrap();
        let mp = reqs.iter().find(|r| r.url.path() == "/create_local_clock").unwrap();
        let body = &mp.body;
        let body_lossy = String::from_utf8_lossy(body);
        assert!(body_lossy.contains("filename=\"cmd.json\""));
        assert!(body_lossy.contains("filename=\"clock_bg.jpg\""));
        assert!(body_lossy.contains("\"ItemIdList\":[\"DispItem_1\"]"));

        // Locate the embedded JPEG bytes between SOI and EOI inside the multipart body.
        let soi = body.windows(2).position(|w| w == [0xFF, 0xD8]).expect("JPEG SOI");
        let eoi = body[soi..].windows(2).rposition(|w| w == [0xFF, 0xD9]).expect("JPEG EOI") + soi + 2;
        assert_eq!(inspect_device_jpeg(&body[soi..eoi]).unwrap(), (480, 480));
    }

    #[tokio::test]
    async fn patch_watchface_supports_json_only_and_multipart() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "FontList": []
            })))
            .mount(&s)
            .await;
        Mock::given(method("POST"))
            .and(path("/patch_local_clock"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 60123
            })))
            .expect(1)
            .mount(&s)
            .await;

        let item: AstroTooClockItem =
            serde_json::from_value(json!({ "item_id": "t1", "disp": 4 })).unwrap();

        // JSON-only patch (no background).
        astrotoo_patch_watchface(
            host(&s),
            Some(300396998),
            60123,
            Some("Updated".into()),
            None,
            vec![item.clone()],
        )
        .await
        .unwrap();

        // Multipart patch (with background).
        astrotoo_patch_watchface(
            host(&s),
            Some(300396998),
            60123,
            Some("Updated".into()),
            Some(test_png_data_url(64, 64)),
            vec![item],
        )
        .await
        .unwrap();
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

        let cats = get_store_categories_at(&store.uri(), None, "en").await.unwrap();
        assert_eq!(cats.len(), 1);
        assert_eq!(cats[0].classify_id, 4);

        let clocks = get_store_clocks_at(&store.uri(), None, 4, 1, 48, "en").await.unwrap();
        assert_eq!(clocks.len(), 1);
        assert_eq!(clocks[0].clock_id, 2214);
        assert_eq!(clocks[0].preview_url, "https://f.divoom-gz.com/group1/m.webp");

        let detail = get_store_clock_detail_at(&store.uri(), None, 2214).await.unwrap();
        assert_eq!(detail.name, "Minimalist Time");
        assert_eq!(detail.items.len(), 1);
    }

    #[tokio::test]
    async fn clock_config_and_sub_clocks_commands_work() {
        let cloud = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetClockConfig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ItemList": [
                    { "ItemType": 8, "ItemId": "WorldTimeSearch1", "ItemName": "Time zone", "ItemValue": "MSK-3#Moscow#", "ItemValueName": "Moscow" }
                ]
            })))
            .mount(&cloud)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetSubClockList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockList": [{ "ClockId": 1737, "ClockName": "Cyber Currency", "ImagePixelId": "group1/cc.webp" }]
            })))
            .mount(&cloud)
            .await;
        Mock::given(method("POST"))
            .and(path("/Channel/SetClockConfig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .expect(1)
            .mount(&cloud)
            .await;

        let device = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .expect(2)
            .mount(&device)
            .await;

        let cfg = get_clock_config_at(&cloud.uri(), Some(300396998), 1736, "en").await.unwrap();
        assert_eq!(cfg.items.len(), 1);
        assert_eq!(cfg.items[0].item_id, "WorldTimeSearch1");

        let subs = get_sub_clocks_at(&cloud.uri(), Some(300396998), 1012, "en").await.unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].clock_id, 1737);

        let updates = vec![AstroTooClockConfigUpdateItem {
            item_type: 8,
            item_id: "WorldTimeSearch1".into(),
            item_value: "MSK-3#Moscow#".into(),
            item_value_name: "Moscow".into(),
        }];
        set_clock_config_at(&cloud.uri(), &host(&device), Some(300396998), 1736, &updates, true)
            .await
            .unwrap();

        let lan_reqs = device.received_requests().await.unwrap();
        assert_eq!(lan_reqs.len(), 2);
        let first: Value = serde_json::from_slice(&lan_reqs[0].body).unwrap();
        let second: Value = serde_json::from_slice(&lan_reqs[1].body).unwrap();
        assert_eq!(first["Command"], "Channel/SetClockConfig");
        assert_eq!(second["Command"], "Channel/SetClockSelectId");
        assert_eq!(second["ClockId"], 1736);

        let err = set_clock_config_at(&cloud.uri(), &host(&device), None, 1736, &updates, false)
            .await
            .unwrap_err();
        assert!(err.contains("DeviceId"), "{err}");
    }
}
