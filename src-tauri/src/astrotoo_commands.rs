//! HTTP transport and Tauri commands for Divoom **AstroToo** (port 9000).
//! Protocol builders, parsers, JPEG 4:2:0 encoding, and multipart framing live
//! in `astrotoo_protocol.rs`.

use std::io::Cursor;
use std::time::Duration;

use base64::{engine::general_purpose, Engine as _};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::astrotoo_protocol::{
    astrotoo_url, build_envelope, build_multipart_body, build_ustar_archive,
    check_astrotoo_response, encode_astrotoo_jpeg, ensure_item_ids, extract_clock_id,
    parse_brightness, parse_capabilities, parse_clock_info, parse_device_clock_list,
    parse_font_list, parse_share_result, prepare_astrotoo_slot_asset, remap_unavailable_fonts,
    truncate_utf8, AstroTooCapabilities, AstroTooClockInfo, AstroTooClockItem,
    AstroTooDeviceClock, AstroTooFont, AstroTooShareResult, ASTROTOO_CANVAS_SIZE, BOUNDARY_ASSET,
    BOUNDARY_CREATE, BOUNDARY_PATCH, CLOUD_CHINA_REVIEW_BASE,
};

#[derive(Debug, Clone, Deserialize)]
pub struct AstroTooItemAssetUpload {
    pub item_index: usize,
    pub data: String,
}

fn parse_hex_rgb(hex: Option<&str>) -> [u8; 3] {
    let Some(raw) = hex.map(str::trim) else {
        return [0, 0, 0];
    };
    let s = raw.strip_prefix('#').unwrap_or(raw);
    if s.len() != 6 {
        return [0, 0, 0];
    }
    let Ok(r) = u8::from_str_radix(&s[0..2], 16) else {
        return [0, 0, 0];
    };
    let Ok(g) = u8::from_str_radix(&s[2..4], 16) else {
        return [0, 0, 0];
    };
    let Ok(b) = u8::from_str_radix(&s[4..6], 16) else {
        return [0, 0, 0];
    };
    [r, g, b]
}

async fn prepare_bundled_assets(
    items: &mut [AstroTooClockItem],
    item_assets: Option<Vec<AstroTooItemAssetUpload>>,
    bg_rgb: [u8; 3],
    is_create: bool,
) -> Result<Vec<(usize, String, Vec<u8>)>, String> {
    let mut prepared_list: Vec<(usize, String, Vec<u8>)> = Vec::new();
    let mut bundled_indices = std::collections::HashSet::new();

    if let Some(uploads) = item_assets {
        for upload in uploads {
            let idx = upload.item_index;
            let Some(item) = items.get(idx) else {
                continue;
            };
            let target_w = item.w.clamp(1, ASTROTOO_CANVAS_SIZE);
            let target_h = item.h.clamp(1, ASTROTOO_CANVAS_SIZE);
            let (raw_bytes, _) = decode_raw_data_url(&upload.data)?;

            let prepared = tokio::task::spawn_blocking(move || {
                prepare_astrotoo_slot_asset(&raw_bytes, target_w, target_h, bg_rgb)
            })
            .await
            .map_err(|e| format!("Element asset preparation task failed: {}", e))??;

            let leaf = format!("element_{}.{}", idx, prepared.ext);
            if let Some(slot) = items.get_mut(idx) {
                slot.image_addr = leaf.clone();
                slot.bundle_image = Some(leaf.clone());
            }
            bundled_indices.insert(idx);
            prepared_list.push((idx, leaf, prepared.bytes));
        }
    }

    if is_create {
        for (idx, item) in items.iter_mut().enumerate() {
            if bundled_indices.contains(&idx) {
                continue;
            }
            let addr = item.image_addr.trim();
            if !addr.is_empty() && !addr.starts_with("http://") && !addr.starts_with("https://") {
                item.image_addr.clear();
            }
            item.bundle_image = None;
        }
    }

    Ok(prepared_list)
}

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

/// Selects a watchface on an AstroToo device over its LAN HTTP API.
pub(crate) async fn select_astrotoo_clock(
    ip_address: &str,
    device_id: Option<u64>,
    clock_id: u64,
) -> Result<(), String> {
    if clock_id == 0 {
        return Err("ClockId must be greater than 0".to_string());
    }
    post_divoom_api(
        ip_address,
        "Channel/SetClockSelectId",
        device_id,
        json!({ "ClockId": clock_id }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

/// Notifies AstroToo firmware after a cloud `Channel/SetClockConfig` update so
/// it clears its cache and pulls the new widget parameters right away.
pub(crate) async fn apply_astrotoo_clock_config(
    ip_address: &str,
    device_id: u64,
    clock_id: u64,
) -> Result<(), String> {
    let _ = post_divoom_api(
        ip_address,
        "Channel/SetClockConfig",
        Some(device_id),
        json!({ "ClockId": clock_id }),
        JSON_TIMEOUT,
    )
    .await;
    post_divoom_api(
        ip_address,
        "Channel/SetClockSelectId",
        Some(device_id),
        json!({ "ClockId": clock_id }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

/// Reads current AstroToo display brightness (0..=100; 0 when the screen is off).
/// Verified on firmware 530085: both `Sys/GetBrightness` and `Channel/GetClockInfo`
/// return the live value.
pub(crate) async fn get_astrotoo_brightness(
    ip_address: &str,
    device_id: Option<u64>,
) -> Result<Option<u8>, String> {
    let json = post_divoom_api(
        ip_address,
        "Sys/GetBrightness",
        device_id,
        json!({}),
        JSON_TIMEOUT,
    )
    .await?;
    Ok(parse_brightness(&json))
}

/// Sets AstroToo display brightness (0..=100).
pub(crate) async fn set_astrotoo_brightness(
    ip_address: &str,
    device_id: Option<u64>,
    brightness: u8,
) -> Result<(), String> {
    post_divoom_api(
        ip_address,
        "Channel/SetBrightness",
        device_id,
        json!({ "Brightness": brightness.min(100) }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

/// Turns the AstroToo display on (`true`) or off (`false`).
pub(crate) async fn set_astrotoo_screen_on(
    ip_address: &str,
    device_id: Option<u64>,
    on: bool,
) -> Result<(), String> {
    post_divoom_api(
        ip_address,
        "Channel/OnOffScreen",
        device_id,
        json!({ "OnOff": u8::from(on) }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

/// Sets AstroToo clock format (`true` = 24h, `false` = 12h). Verified on
/// firmware 530085 via live snapshot (`15:59` ↔ `03:59`).
pub(crate) async fn set_astrotoo_time24_flag(
    ip_address: &str,
    device_id: Option<u64>,
    is_24h: bool,
) -> Result<(), String> {
    post_divoom_api(
        ip_address,
        "Device/SetTime24Flag",
        device_id,
        json!({ "Mode": u8::from(is_24h) }),
        JSON_TIMEOUT,
    )
    .await
    .map(|_| ())
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn astrotoo_get_brightness(
    ip_address: String,
    device_id: Option<u64>,
) -> Result<Option<u8>, String> {
    get_astrotoo_brightness(&ip_address, device_id).await
}

#[tauri::command]
pub async fn astrotoo_set_brightness(
    ip_address: String,
    device_id: Option<u64>,
    brightness: u8,
) -> Result<(), String> {
    set_astrotoo_brightness(&ip_address, device_id, brightness).await
}

#[tauri::command]
pub async fn astrotoo_set_switch_screen(
    ip_address: String,
    device_id: Option<u64>,
    on: bool,
) -> Result<(), String> {
    set_astrotoo_screen_on(&ip_address, device_id, on).await
}

#[tauri::command]
pub async fn astrotoo_set_time24_flag(
    ip_address: String,
    device_id: Option<u64>,
    is_24h: bool,
) -> Result<(), String> {
    set_astrotoo_time24_flag(&ip_address, device_id, is_24h).await
}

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
pub async fn astrotoo_create_watchface(
    ip_address: String,
    device_id: Option<u64>,
    clock_name: String,
    background_data: String,
    mut items: Vec<AstroTooClockItem>,
    background_color: Option<String>,
    item_assets: Option<Vec<AstroTooItemAssetUpload>>,
) -> Result<u64, String> {
    let clean_name = truncate_utf8(clock_name.trim(), 63).to_string();
    if clean_name.is_empty() {
        return Err("Watchface name cannot be empty".to_string());
    }

    let bg_img = crate::draw_commands::decode_base64_image(&background_data)?;
    let jpeg_bytes = tokio::task::spawn_blocking(move || encode_astrotoo_jpeg(&bg_img))
        .await
        .map_err(|e| format!("JPEG encoding task failed: {}", e))??;

    let bg_rgb = parse_hex_rgb(background_color.as_deref());
    let bundled = prepare_bundled_assets(&mut items, item_assets, bg_rgb, true).await?;

    let device_fonts = try_fetch_device_fonts(&ip_address, device_id).await;
    remap_unavailable_fonts(&mut items, &device_fonts);
    let item_id_list = ensure_item_ids(&mut items);

    let (dial_assets, upload_bytes, upload_filename) = if bundled.is_empty() {
        ("image", jpeg_bytes, "clock_bg.jpg")
    } else {
        let mut tar_entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + bundled.len());
        tar_entries.push(("clock_bg.jpg", &jpeg_bytes));
        for (_, leaf, bytes) in &bundled {
            tar_entries.push((leaf.as_str(), bytes.as_slice()));
        }
        let tar = build_ustar_archive(&tar_entries);
        ("bundle", tar, "clock_assets.tar")
    };

    let meta = build_envelope(
        "Device/CreateLocalClock",
        device_id,
        json!({
            "DialAssets": dial_assets,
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
        &upload_bytes,
        upload_filename,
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
    background_color: Option<String>,
    item_assets: Option<Vec<AstroTooItemAssetUpload>>,
) -> Result<(), String> {
    let bg_rgb = parse_hex_rgb(background_color.as_deref());
    let bundled = prepare_bundled_assets(&mut items, item_assets, bg_rgb, false).await?;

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

    if !bundled.is_empty() {
        let jpeg_bytes = if let Some(bg_data) = background_data.filter(|s| !s.trim().is_empty()) {
            let bg_img = crate::draw_commands::decode_base64_image(&bg_data)?;
            tokio::task::spawn_blocking(move || encode_astrotoo_jpeg(&bg_img))
                .await
                .map_err(|e| format!("JPEG encoding task failed: {}", e))??
        } else {
            tokio::task::spawn_blocking(move || {
                let solid = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                    ASTROTOO_CANVAS_SIZE,
                    ASTROTOO_CANVAS_SIZE,
                    image::Rgb(bg_rgb),
                ));
                encode_astrotoo_jpeg(&solid)
            })
            .await
            .map_err(|e| format!("JPEG encoding task failed: {}", e))??
        };

        let mut tar_entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + bundled.len());
        tar_entries.push(("clock_bg.jpg", &jpeg_bytes));
        let mut item_patch_list = Vec::with_capacity(bundled.len());
        for (idx, leaf, bytes) in &bundled {
            tar_entries.push((leaf.as_str(), bytes.as_slice()));
            item_patch_list.push(json!({
                "index": idx,
                "patch": { "bundle_image": leaf },
            }));
        }
        let tar = build_ustar_archive(&tar_entries);

        extra.insert("DialAssets".to_string(), json!("bundle"));
        extra.insert("ItemPatchList".to_string(), json!(item_patch_list));
        let meta = build_envelope("Device/PatchLocalClockInfo", device_id, Value::Object(extra));
        post_multipart(
            &ip_address,
            "/patch_local_clock",
            &meta,
            &tar,
            "clock_assets.tar",
            BOUNDARY_PATCH,
        )
        .await
        .map(|_| ())
    } else if let Some(bg_data) = background_data.filter(|s| !s.trim().is_empty()) {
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

        select_astrotoo_clock(&host(&s), Some(300396998), 42)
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
            None,
            None,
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
            None,
            None,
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
            None,
            None,
        )
        .await
        .unwrap();
    }

    fn test_animated_gif_data_url() -> String {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame, Rgba, RgbaImage};
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            enc.set_repeat(Repeat::Infinite).unwrap();
            let frames = [[255u8, 0, 0, 255], [0, 255, 0, 255]]
                .into_iter()
                .map(|c| {
                    Frame::from_parts(
                        RgbaImage::from_pixel(32, 32, Rgba(c)),
                        0,
                        0,
                        Delay::from_numer_denom_ms(100, 1),
                    )
                });
            enc.encode_frames(frames).unwrap();
        }
        format!(
            "data:image/gif;base64,{}",
            general_purpose::STANDARD.encode(&buf)
        )
    }

    #[tokio::test]
    async fn create_and_patch_with_animated_assets_send_ustar_bundle() {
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
                "ClockId": 60456
            })))
            .expect(1)
            .mount(&s)
            .await;
        Mock::given(method("POST"))
            .and(path("/patch_local_clock"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 60456
            })))
            .expect(1)
            .mount(&s)
            .await;

        let items: Vec<AstroTooClockItem> = vec![
            serde_json::from_value(json!({ "disp": 13, "w": 64, "h": 64, "image_addr": "stale.png" })).unwrap(),
            serde_json::from_value(json!({ "disp": 4, "font": 6, "image_addr": "missing.bin" })).unwrap(),
            serde_json::from_value(json!({ "disp": 173, "w": 48, "h": 48 })).unwrap(),
        ];
        let fake_webp = b"RIFF\x18\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x02\x00\x00\x00\x0f\x00\x00\x0f\x00\x00ANIM";
        let webp_url = format!(
            "data:image/webp;base64,{}",
            general_purpose::STANDARD.encode(fake_webp)
        );
        let uploads = vec![
            AstroTooItemAssetUpload { item_index: 0, data: test_animated_gif_data_url() },
            AstroTooItemAssetUpload { item_index: 2, data: webp_url },
        ];

        let created_id = astrotoo_create_watchface(
            host(&s),
            Some(300396998),
            "Animated".into(),
            test_png_data_url(80, 80),
            items.clone(),
            Some("#112233".into()),
            Some(uploads.clone()),
        )
        .await
        .unwrap();
        assert_eq!(created_id, 60456);

        astrotoo_patch_watchface(
            host(&s),
            Some(300396998),
            60456,
            Some("Animated".into()),
            None,
            items,
            Some("#112233".into()),
            Some(uploads),
        )
        .await
        .unwrap();

        let reqs = s.received_requests().await.unwrap();
        let create_body = String::from_utf8_lossy(
            &reqs.iter().find(|r| r.url.path() == "/create_local_clock").unwrap().body,
        )
        .to_string();
        assert!(create_body.contains("filename=\"clock_assets.tar\""));
        assert!(create_body.contains("\"DialAssets\":\"bundle\""));
        assert!(create_body.contains("\"bundle_image\":\"element_0.bin\""));
        assert!(create_body.contains("\"bundle_image\":\"element_2.webp\""));
        assert!(!create_body.contains("missing.bin"), "non-bundled local ref cleared on create");
        assert!(create_body.contains("clock_bg.jpg"));
        assert!(create_body.contains("element_0.bin"));
        assert!(create_body.contains("element_2.webp"));
        assert!(create_body.contains("ustar"));
        assert!(create_body.contains("DIVM"));

        let patch_body = String::from_utf8_lossy(
            &reqs.iter().find(|r| r.url.path() == "/patch_local_clock").unwrap().body,
        )
        .to_string();
        assert!(patch_body.contains("filename=\"clock_assets.tar\""));
        assert!(patch_body.contains("\"DialAssets\":\"bundle\""));
        assert!(patch_body.contains("\"ItemPatchList\""));
        assert!(patch_body.contains("\"bundle_image\":\"element_0.bin\""));
        assert!(patch_body.contains("\"bundle_image\":\"element_2.webp\""));
    }

    #[tokio::test]
    async fn brightness_screen_power_and_time24_commands_work() {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "Brightness": 65
            })))
            .mount(&s)
            .await;

        let b = astrotoo_get_brightness(host(&s), Some(300493649))
            .await
            .unwrap();
        assert_eq!(b, Some(65));

        astrotoo_set_brightness(host(&s), Some(300493649), 150)
            .await
            .unwrap();
        astrotoo_set_switch_screen(host(&s), Some(300493649), true)
            .await
            .unwrap();
        astrotoo_set_switch_screen(host(&s), Some(300493649), false)
            .await
            .unwrap();
        astrotoo_set_time24_flag(host(&s), Some(300493649), true)
            .await
            .unwrap();
        astrotoo_set_time24_flag(host(&s), Some(300493649), false)
            .await
            .unwrap();

        let reqs = s.received_requests().await.unwrap();
        let payloads: Vec<Value> = reqs
            .iter()
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect();
        assert_eq!(payloads[0]["Command"], "Sys/GetBrightness");
        assert_eq!(payloads[1]["Command"], "Channel/SetBrightness");
        assert_eq!(payloads[1]["Brightness"], 100, "clamped to 100");
        assert_eq!(payloads[2]["Command"], "Channel/OnOffScreen");
        assert_eq!(payloads[2]["OnOff"], 1);
        assert_eq!(payloads[3]["Command"], "Channel/OnOffScreen");
        assert_eq!(payloads[3]["OnOff"], 0);
        assert_eq!(payloads[4]["Command"], "Device/SetTime24Flag");
        assert_eq!(payloads[4]["Mode"], 1);
        assert_eq!(payloads[5]["Command"], "Device/SetTime24Flag");
        assert_eq!(payloads[5]["Mode"], 0);

        let err_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 2,
                "ReturnMessage": "unsupported"
            })))
            .mount(&err_server)
            .await;
        assert!(astrotoo_get_brightness(host(&err_server), None).await.is_err());
        assert!(astrotoo_set_brightness(host(&err_server), None, 50).await.is_err());
        assert!(astrotoo_set_switch_screen(host(&err_server), None, false).await.is_err());
        assert!(astrotoo_set_time24_flag(host(&err_server), None, true).await.is_err());
    }
}
