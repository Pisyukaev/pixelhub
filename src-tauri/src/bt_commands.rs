//! Tauri commands for Bluetooth Classic Divoom devices (Timebox Evo, Pixoo Max).
//!
//! All blocking RFCOMM I/O runs inside `tokio::task::spawn_blocking` so the
//! async runtime and UI thread stay responsive while connecting or uploading
//! multi-packet animations.

use std::time::Duration;

use chrono::{Datelike, Local, Timelike};
use serde::{Deserialize, Serialize};

use crate::bt_transport::{self, BtDiagnostic, BtPairedDevice};
use crate::divoom_bt as bt;
use crate::gif_frames;

const READ_WAIT: Duration = Duration::from_millis(500);
const ANIM_PACKET_WAIT: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtDeviceSettingsDto {
    pub brightness: Option<u8>,
    pub channel: Option<u8>,
    pub raw_hex: String,
    pub got_reply: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtCommandResult {
    pub ack_ok: Option<bool>,
    pub rx_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtSendImageResult {
    pub frames_sent: usize,
    pub total_frames: usize,
    pub truncated: bool,
    pub packets_sent: usize,
    pub matrix_size: u8,
    pub rx_hex: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BtClockOptions {
    pub time24: bool,
    pub clock_type: u8,
    pub show_time: bool,
    pub show_weather: bool,
    pub show_temp: bool,
    pub show_calendar: bool,
    pub color: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BtLightingOptions {
    pub color: String,
    pub brightness: u8,
    pub pattern: u8,
    pub power_on: bool,
}

fn summarize_reply(rx: &[u8]) -> BtCommandResult {
    let parsed = bt::parse_frames(rx);
    let ack_ok = parsed.last().map(|r| r.is_ok);
    BtCommandResult {
        ack_ok,
        rx_hex: bt::to_hex_truncated(rx, 64),
    }
}

async fn send_single(address: String, frame: Vec<u8>) -> Result<BtCommandResult, String> {
    tokio::task::spawn_blocking(move || {
        let rx = bt_transport::manager().send_frame(&address, &frame, READ_WAIT)?;
        Ok(summarize_reply(&rx))
    })
    .await
    .map_err(|e| format!("Bluetooth task failed: {}", e))?
}

#[tauri::command]
pub fn bt_is_supported() -> bool {
    bt_transport::manager().is_supported()
}

#[tauri::command]
pub async fn bt_list_paired_devices() -> Result<Vec<BtPairedDevice>, String> {
    tokio::task::spawn_blocking(|| bt_transport::manager().list_paired_devices())
        .await
        .map_err(|e| format!("Bluetooth task failed: {}", e))?
}

#[tauri::command]
pub async fn bt_connect(address: String) -> Result<BtDiagnostic, String> {
    tokio::task::spawn_blocking(move || {
        bt_transport::manager().connect(&address)?;
        Ok(bt_transport::manager().diagnostic(&address))
    })
    .await
    .map_err(|e| format!("Bluetooth task failed: {}", e))?
}

#[tauri::command]
pub async fn bt_disconnect(address: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        bt_transport::manager().disconnect(&address);
    })
    .await
    .map_err(|e| format!("Bluetooth task failed: {}", e))?;
    Ok(())
}

#[tauri::command]
pub async fn bt_get_settings(address: String) -> Result<BtDeviceSettingsDto, String> {
    tokio::task::spawn_blocking(move || {
        let frame = bt::cmd_get_settings();
        let rx = bt_transport::manager().send_frame(&address, &frame, READ_WAIT)?;
        if rx.is_empty() {
            return Ok(BtDeviceSettingsDto {
                brightness: None,
                channel: None,
                raw_hex: String::new(),
                got_reply: false,
            });
        }
        let responses = bt::parse_frames(&rx);
        let parsed = bt::parse_bt_settings(&responses);
        Ok(BtDeviceSettingsDto {
            brightness: parsed.as_ref().and_then(|s| s.brightness),
            channel: parsed.as_ref().and_then(|s| s.channel),
            raw_hex: bt::to_hex_truncated(&rx, 64),
            got_reply: true,
        })
    })
    .await
    .map_err(|e| format!("Bluetooth task failed: {}", e))?
}

#[tauri::command]
pub async fn bt_set_brightness(address: String, value: u8) -> Result<BtCommandResult, String> {
    send_single(address, bt::cmd_set_brightness(value)).await
}

#[tauri::command]
pub async fn bt_set_channel(address: String, channel: u8) -> Result<BtCommandResult, String> {
    send_single(address, bt::cmd_set_channel(channel)).await
}

#[tauri::command]
pub async fn bt_set_clock(
    address: String,
    options: BtClockOptions,
) -> Result<BtCommandResult, String> {
    let rgb = bt::parse_hex_rgb(&options.color)?;
    let frame = bt::cmd_set_clock(
        options.time24,
        options.clock_type,
        options.show_time,
        options.show_weather,
        options.show_temp,
        options.show_calendar,
        rgb,
    );
    send_single(address, frame).await
}

#[tauri::command]
pub async fn bt_set_lighting(
    address: String,
    options: BtLightingOptions,
) -> Result<BtCommandResult, String> {
    let rgb = bt::parse_hex_rgb(&options.color)?;
    let frame = bt::cmd_set_lighting(rgb, options.brightness, options.pattern, options.power_on);
    send_single(address, frame).await
}

#[tauri::command]
pub async fn bt_set_temperature_mode(
    address: String,
    fahrenheit: bool,
) -> Result<BtCommandResult, String> {
    send_single(address, bt::cmd_set_temperature_unit(fahrenheit)).await
}

#[tauri::command]
pub async fn bt_sync_time(address: String) -> Result<BtCommandResult, String> {
    let now = Local::now();
    let frame = bt::cmd_set_date_time(
        now.year() as u16,
        now.month() as u8,
        now.day() as u8,
        now.hour() as u8,
        now.minute() as u8,
        now.second() as u8,
    );
    send_single(address, frame).await
}

#[tauri::command]
pub async fn bt_send_image(
    address: String,
    image_data: String,
    matrix_size: u8,
) -> Result<BtSendImageResult, String> {
    let size = bt::BtMatrixSize::from_u8(matrix_size)?;
    let dim = size.dimension();

    tokio::task::spawn_blocking(move || {
        let bytes = gif_frames::decode_base64_bytes(&image_data)?;

        if gif_frames::is_gif(&bytes) {
            let anim = gif_frames::decode_gif_frames(&bytes, None, dim)?;
            if anim.frames.len() > 1 {
                let mut encoded_frames: Vec<Vec<u8>> = Vec::new();
                let mut total_bytes = 0usize;
                let mut truncated = anim.truncated;

                for frame in &anim.frames {
                    let rgb = bt::rgba_to_rgb_pixels(&frame.rgba);
                    let delay_ms = frame.delay_ms.min(u16::MAX as u32) as u16;
                    let encoded = bt::encode_image_frame(size, &rgb, delay_ms)?;
                    if !encoded_frames.is_empty()
                        && total_bytes + encoded.len() > bt::MAX_ANIMATION_BYTES
                    {
                        truncated = true;
                        break;
                    }
                    total_bytes += encoded.len();
                    encoded_frames.push(encoded);
                }

                let packets = bt::cmd_set_animation(&encoded_frames)?;
                let packets_sent = packets.len();
                let rx =
                    bt_transport::manager().send_frames(&address, &packets, ANIM_PACKET_WAIT)?;

                return Ok(BtSendImageResult {
                    frames_sent: encoded_frames.len(),
                    total_frames: anim.total_frames,
                    truncated,
                    packets_sent,
                    matrix_size,
                    rx_hex: bt::to_hex_truncated(&rx, 64),
                });
            }
        }

        let rgba = gif_frames::prepare_static_image(&bytes, dim)?;
        let rgb = bt::rgba_to_rgb_pixels(&rgba);
        let encoded = bt::encode_image_frame(size, &rgb, 0)?;
        let frame = bt::cmd_set_static_image(&encoded);
        let rx = bt_transport::manager().send_frame(&address, &frame, READ_WAIT)?;

        Ok(BtSendImageResult {
            frames_sent: 1,
            total_frames: 1,
            truncated: false,
            packets_sent: 1,
            matrix_size,
            rx_hex: bt::to_hex_truncated(&rx, 64),
        })
    })
    .await
    .map_err(|e| format!("Bluetooth task failed: {}", e))?
}

#[tauri::command]
pub fn bt_get_diagnostic(address: String) -> BtDiagnostic {
    bt_transport::manager().diagnostic(&address)
}
