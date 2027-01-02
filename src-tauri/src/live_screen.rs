//! Live screens: a static background with values (CPU load, temperatures, ...)
//! that the Times Gate keeps up to date by itself, without flicker.
//!
//! `send_live_screen` stores the screen's background (as a 128 × 128 GIF) and
//! its text templates, then sends `Draw/SendHttpItemList` with URLs pointing at
//! a small HTTP server in this process. The device downloads the background
//! once and then polls one URL per value every `UPDATE_SECONDS`; the server
//! answers `{"DispData": "<template with current metrics>"}`. Re-sending a
//! picture every second instead made the screen flash "loading..." on about
//! one update in ten.
//!
//! The device opens connections to this PC, so Windows Firewall must allow
//! inbound connections for the app (the installer adds a rule; in dev Windows
//! asks once). Values stop updating while the app is not running.

use std::collections::HashMap;
use std::net::{IpAddr, UdpSocket};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use image::DynamicImage;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::divoom_api::send_command_with_timeout;
use crate::divoom_protocol::{self as proto, NetTextItem};
use crate::draw_commands::{bump_upload_seq, decode_base64_image};
use crate::gif_frames;
use crate::system_metrics::{get_system_metrics, SystemMetrics};

/// Port tried first; any free port is used if it is taken.
const PREFERRED_PORT: u16 = 47630;
/// How often the device fetches each value. The author of a similar
/// integration notes that very short intervals can freeze the device's lights.
const UPDATE_SECONDS: u32 = 2;
/// Several values are fetched at once; they share one metrics reading.
const METRICS_MAX_AGE: Duration = Duration::from_millis(1500);
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 8 * 1024;
const LCD_SIZE: u32 = 128;
/// Shown in place of a value that is not available (e.g. no GPU sensor).
const MISSING_VALUE: &str = "--";

/// A text whose `template` contains placeholders such as `{cpu}`; fields keep
/// their snake_case names on the JS side.
#[derive(Debug, Clone, Deserialize)]
pub struct LiveText {
    /// Frontend element id (kept in the IPC payload for compatibility; wire
    /// `TextId`s are assigned 1-based in `build_wire_items`).
    #[allow(dead_code)]
    pub id: u32,
    pub template: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    /// Device font id (see DEVICE_FONTS in src/constants.ts).
    pub font: u32,
    pub color: String,
    /// 1 left, 2 center, 3 right.
    pub align: u32,
}

struct LiveScreen {
    gif: Vec<u8>,
    /// Goes into the background URL so the device downloads a new one.
    version: u64,
    templates: HashMap<u32, String>,
    /// Kept for the app's preview of the screen (`current`).
    texts: Vec<LiveText>,
    sent_at: Instant,
    /// Last time the device fetched the background or a value.
    last_fetch: Option<Instant>,
}

type ScreenKey = (String, u32);

fn screens() -> &'static Mutex<HashMap<ScreenKey, LiveScreen>> {
    static SCREENS: OnceLock<Mutex<HashMap<ScreenKey, LiveScreen>>> = OnceLock::new();
    SCREENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called when a screen gets a static picture: its live values are no longer served.
pub fn forget(ip_address: &str, screen_index: u32) {
    lock(screens()).remove(&(ip_address.to_string(), screen_index));
}

/// For each of the 5 screens of a device: seconds since the device last
/// fetched anything of its live screen (or since it was sent, if never), or
/// `None` if the screen is not live. A device polls every `UPDATE_SECONDS`,
/// so a long silence means it no longer shows the screen (e.g. it rebooted).
#[tauri::command]
pub fn get_live_screen_idle(ip_address: String) -> Vec<Option<u64>> {
    let screens = lock(screens());
    (0..5)
        .map(|i| {
            screens
                .get(&(ip_address.clone(), i))
                .map(|s| s.last_fetch.unwrap_or(s.sent_at).elapsed().as_secs())
        })
        .collect()
}

#[tauri::command]
pub async fn send_live_screen(
    ip_address: String,
    screen_index: u32,
    background: String,
    texts: Vec<LiveText>,
    overlay: Option<String>,
) -> Result<(), String> {
    bump_upload_seq(&ip_address, screen_index);
    let gif = tokio::task::spawn_blocking(move || {
        encode_background_gif(&background, overlay.as_deref())
    })
    .await
    .map_err(|e| format!("Failed to encode background: {}", e))??;
    let port = server_port().await?;
    let host = local_ip_towards(&ip_address)?;
    let base = format!("http://{}:{}", host, port);
    let (templates, items) = build_wire_items(&base, &ip_address, screen_index, &texts);

    let version = {
        let mut screens = lock(screens());
        let key = (ip_address.clone(), screen_index);
        let version = screens.get(&key).map_or(1, |s| s.version + 1);
        screens.insert(
            key,
            LiveScreen {
                gif,
                version,
                templates,
                texts: texts.clone(),
                sent_at: Instant::now(),
                last_fetch: None,
            },
        );
        version
    };

    let background_url = format!("{}/bg/{}/{}/{}.gif", base, ip_address, screen_index, version);

    send_command_with_timeout(
        &ip_address,
        &proto::send_http_item_list(screen_index, &background_url, &items),
        SEND_TIMEOUT,
    )
    .await
    .map(|_| crate::screen_state::set_live(&ip_address, screen_index))
    .map_err(|e| format!("Failed to send live screen: {}", e))
}

fn build_wire_items(
    base: &str,
    ip_address: &str,
    screen_index: u32,
    texts: &[LiveText],
) -> (HashMap<u32, String>, Vec<NetTextItem>) {
    let mut templates = HashMap::with_capacity(texts.len());
    let mut items = Vec::with_capacity(texts.len());
    for (idx, t) in texts.iter().enumerate() {
        // The Times Gate ignores `TextId: 0` in `Draw/SendHttpItemList`, so
        // assign 1-based wire IDs regardless of the frontend's element IDs.
        let wire_id = (idx as u32) + 1;
        templates.insert(wire_id, t.template.clone());
        items.push(NetTextItem {
            text_id: wire_id,
            x: t.x.min(LCD_SIZE - 1),
            y: t.y.min(LCD_SIZE - 1),
            width: t.width.clamp(1, LCD_SIZE),
            font: t.font,
            color: t.color.clone(),
            align: t.align,
            url: format!("{}/text/{}/{}/{}", base, ip_address, screen_index, wire_id),
            update_seconds: UPDATE_SECONDS,
        });
    }
    (templates, items)
}

/// A live text as the device shows it now; fields stay snake_case on the JS side.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShownText {
    pub text: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub font: u32,
    pub color: String,
    pub align: u32,
}

/// A live screen's background GIF and its texts with the values the device
/// gets now, or `None` if the screen is not live.
pub async fn current(ip_address: &str, screen_index: u32) -> Option<(Vec<u8>, Vec<ShownText>)> {
    let (gif, texts) = {
        let screens = lock(screens());
        let s = screens.get(&(ip_address.to_string(), screen_index))?;
        (s.gif.clone(), s.texts.clone())
    };
    let metrics = if texts.iter().any(|t| uses_metrics(&t.template)) {
        cached_metrics().await
    } else {
        None
    };
    let texts = texts
        .into_iter()
        .map(|t| ShownText {
            text: render_template(&t.template, metrics.as_ref()),
            x: t.x,
            y: t.y,
            width: t.width,
            font: t.font,
            color: t.color,
            align: t.align,
        })
        .collect();
    Some((gif, texts))
}

fn encode_gif(img: DynamicImage) -> Result<Vec<u8>, String> {
    let rgba = img
        .resize_exact(LCD_SIZE, LCD_SIZE, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut buffer = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut buffer)
        .encode(rgba.as_raw(), LCD_SIZE, LCD_SIZE, image::ColorType::Rgba8)
        .map_err(|e| format!("Failed to encode background: {}", e))?;
    Ok(buffer)
}

/// Encodes the live screen background as a 128 × 128 GIF. If `background` is an
/// animated GIF, all frames (up to `MAX_GIF_FRAMES`) are preserved with the
/// optional static-text `overlay` drawn over each frame.
fn encode_background_gif(background: &str, overlay: Option<&str>) -> Result<Vec<u8>, String> {
    let bytes = gif_frames::decode_base64_bytes(background)?;
    if gif_frames::is_gif(&bytes) {
        let text_overlay = gif_frames::decode_overlay(overlay, LCD_SIZE)?;
        if text_overlay.is_none() && gif_frames::is_ready_animated_gif(&bytes, LCD_SIZE) {
            return Ok(bytes);
        }
        let anim = gif_frames::decode_gif_frames(&bytes, text_overlay.as_ref(), LCD_SIZE)?;
        if anim.frames.len() > 1 {
            return gif_frames::encode_animated_gif(&anim.frames);
        }
        return encode_gif(DynamicImage::ImageRgba8(anim.frames[0].rgba.clone()));
    }
    let mut img = decode_base64_image(background)?;
    if let Some(ov) = gif_frames::decode_overlay(overlay, LCD_SIZE)? {
        let mut rgba = img
            .resize_exact(LCD_SIZE, LCD_SIZE, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        image::imageops::overlay(&mut rgba, &ov, 0, 0);
        img = DynamicImage::ImageRgba8(rgba);
    }
    encode_gif(img)
}

pub const KNOWN_DEVICE_FONTS: [u32; 6] = [4, 2, 32, 52, 20, 18];

/// All system metric placeholder keys supported in `placeholder_value`.
pub const METRIC_PLACEHOLDER_KEYS: [&str; 20] = [
    "cpu",
    "cpu_temp",
    "gpu",
    "gpu_temp",
    "ram",
    "ram_used",
    "ram_total",
    "disk",
    "cpu_power",
    "cpu_clock",
    "gpu_power",
    "gpu_clock",
    "vram",
    "vram_used",
    "fan_cpu",
    "fan_gpu",
    "fan_case",
    "fan_pump",
    "net_down",
    "net_up",
];

/// True if `key` is a known live placeholder (metrics, clock, game, media, or assistant).
pub fn is_known_placeholder(key: &str) -> bool {
    METRIC_PLACEHOLDER_KEYS.contains(&key)
        || CLOCK_KEYS.contains(&key)
        || crate::gsi::is_game_placeholder(key)
        || crate::media_session::is_media_placeholder(key)
        || crate::assistant::is_assistant_placeholder(key)
}

/// True if `template` contains at least one known `{placeholder}`.
pub fn has_live_placeholder(template: &str) -> bool {
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        if is_known_placeholder(&after[..end]) {
            return true;
        }
        rest = after;
    }
    false
}

/// This PC's address on the interface that routes to the device. Connecting
/// a UDP socket sends nothing; it only picks the route.
fn local_ip_towards(device_ip: &str) -> Result<IpAddr, String> {
    let host = device_ip.split(':').next().unwrap_or(device_ip);
    let socket = UdpSocket::bind(("0.0.0.0", 0))
        .map_err(|e| format!("Failed to find this PC's address: {}", e))?;
    socket
        .connect((host, 80))
        .map_err(|e| format!("Failed to find this PC's address: {}", e))?;
    socket
        .local_addr()
        .map(|addr| addr.ip())
        .map_err(|e| format!("Failed to find this PC's address: {}", e))
}

// ---------------------------------------------------------------------------
// HTTP server
// ---------------------------------------------------------------------------

async fn server_port() -> Result<u16, String> {
    static PORT: tokio::sync::OnceCell<u16> = tokio::sync::OnceCell::const_new();
    PORT.get_or_try_init(|| async {
        let listener = match TcpListener::bind(("0.0.0.0", PREFERRED_PORT)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind(("0.0.0.0", 0))
                .await
                .map_err(|e| format!("Failed to start live screen server: {}", e))?,
        };
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to start live screen server: {}", e))?
            .port();
        tauri::async_runtime::spawn(serve(listener));
        Ok(port)
    })
    .await
    .copied()
}

async fn serve(listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                tauri::async_runtime::spawn(async move {
                    let _ = handle(stream, peer.ip()).await;
                });
            }
            // e.g. too many open files: don't spin.
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
}

async fn handle(mut stream: TcpStream, peer: IpAddr) -> std::io::Result<()> {
    let mut request = Vec::with_capacity(512);
    let read = tokio::time::timeout(REQUEST_TIMEOUT, async {
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..n]);
            if request.windows(4).any(|w| w == b"\r\n\r\n") || request.len() > MAX_REQUEST_BYTES {
                break;
            }
        }
        Ok::<_, std::io::Error>(())
    })
    .await;
    if !matches!(read, Ok(Ok(()))) {
        return Ok(());
    }

    let response = match request_path(&String::from_utf8_lossy(&request)) {
        Some(path) => respond(path, peer).await,
        None => Response::status(400, "Bad Request"),
    };
    stream.write_all(&response.into_bytes()).await?;
    stream.shutdown().await
}

struct Response {
    status: u16,
    reason: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Response {
    fn status(status: u16, reason: &'static str) -> Self {
        Response { status, reason, content_type: "text/plain", body: Vec::new() }
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut bytes = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            self.status,
            self.reason,
            self.content_type,
            self.body.len()
        )
        .into_bytes();
        bytes.extend(self.body);
        bytes
    }
}

async fn respond(path: &str, peer: IpAddr) -> Response {
    let Some(route) = parse_route(path) else {
        return Response::status(404, "Not Found");
    };
    // Each device may read only its own screens (plus this PC, for debugging).
    if !peer.is_loopback() && peer.to_string() != route.ip() {
        return Response::status(403, "Forbidden");
    }

    if !peer.is_loopback() {
        let key = match &route {
            Route::Background { ip, screen } | Route::Text { ip, screen, .. } => (ip.clone(), *screen),
        };
        if let Some(s) = lock(screens()).get_mut(&key) {
            s.last_fetch = Some(Instant::now());
        }
    }

    match route {
        Route::Background { ip, screen } => {
            let gif = lock(screens()).get(&(ip, screen)).map(|s| s.gif.clone());
            match gif {
                Some(body) => Response { status: 200, reason: "OK", content_type: "image/gif", body },
                None => Response::status(404, "Not Found"),
            }
        }
        Route::Text { ip, screen, id } => {
            let template = lock(screens())
                .get(&(ip, screen))
                .and_then(|s| s.templates.get(&id).cloned());
            let Some(template) = template else {
                return Response::status(404, "Not Found");
            };
            // Game screens don't need a (slow) metrics reading.
            let metrics = if uses_metrics(&template) { cached_metrics().await } else { None };
            let text = render_template(&template, metrics.as_ref());
            Response {
                status: 200,
                reason: "OK",
                content_type: "application/json",
                body: json!({ "DispData": text }).to_string().into_bytes(),
            }
        }
    }
}

async fn cached_metrics() -> Option<SystemMetrics> {
    static CACHE: tokio::sync::Mutex<Option<(Instant, SystemMetrics)>> =
        tokio::sync::Mutex::const_new(None);
    let mut cache = CACHE.lock().await;
    if let Some((at, metrics)) = cache.as_ref() {
        if at.elapsed() < METRICS_MAX_AGE {
            return Some(metrics.clone());
        }
    }
    let metrics = get_system_metrics().await.ok()?;
    *cache = Some((Instant::now(), metrics.clone()));
    Some(metrics)
}

/// True if the template has a placeholder other than the game, media, assistant, and clock ones.
fn uses_metrics(template: &str) -> bool {
    template.split('{').skip(1).any(|part| {
        let key = part.split('}').next().unwrap_or(part);
        !crate::gsi::is_game_placeholder(key)
            && !crate::media_session::is_media_placeholder(key)
            && !crate::assistant::is_assistant_placeholder(key)
            && !CLOCK_KEYS.contains(&key)
    })
}

/// Path of a `GET` request line, without the query string.
fn request_path(request: &str) -> Option<&str> {
    let mut parts = request.lines().next()?.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    Some(target.split('?').next().unwrap_or(target))
}

#[derive(Debug, PartialEq)]
enum Route {
    /// `/bg/<ip>/<screen>/<version>.gif`
    Background { ip: String, screen: u32 },
    /// `/text/<ip>/<screen>/<text id>`
    Text { ip: String, screen: u32, id: u32 },
}

impl Route {
    fn ip(&self) -> &str {
        match self {
            Route::Background { ip, .. } | Route::Text { ip, .. } => ip,
        }
    }
}

fn parse_route(path: &str) -> Option<Route> {
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match segments.as_slice() {
        ["bg", ip, screen, file] if file.ends_with(".gif") => Some(Route::Background {
            ip: ip.to_string(),
            screen: screen.parse().ok()?,
        }),
        ["text", ip, screen, id] => Some(Route::Text {
            ip: ip.to_string(),
            screen: screen.parse().ok()?,
            id: id.parse().ok()?,
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------

/// Replaces placeholders such as `{cpu}` with current values. Keys must match
/// LIVE_VALUES in src/constants.ts. Unknown `{...}` is kept as typed.
pub fn render_template(template: &str, metrics: Option<&SystemMetrics>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => match placeholder_value(&after[..end], metrics) {
                Some(value) => {
                    out.push_str(&value.unwrap_or_else(|| MISSING_VALUE.to_string()));
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Placeholders read from the PC's clock, without metrics.
const CLOCK_KEYS: [&str; 5] = ["time", "time_us", "date", "date_us", "uptime"];

/// The PC's local time and date, and how long it has been up.
fn clock_value(key: &str, now: chrono::NaiveDateTime, uptime_secs: u64) -> Option<String> {
    Some(match key {
        "time" => now.format("%H:%M").to_string(),
        "time_us" => now.format("%-I:%M").to_string(),
        "date" => now.format("%d.%m").to_string(),
        "date_us" => now.format("%m/%d").to_string(),
        "uptime" => {
            let (days, hours, minutes) =
                (uptime_secs / 86_400, uptime_secs % 86_400 / 3600, uptime_secs % 3600 / 60);
            if days > 0 {
                format!("{}d {:02}:{:02}", days, hours, minutes)
            } else {
                format!("{}:{:02}", hours, minutes)
            }
        }
        _ => return None,
    })
}

/// `None` for an unknown key; `Some(None)` when the value is unavailable.
fn placeholder_value(key: &str, metrics: Option<&SystemMetrics>) -> Option<Option<String>> {
    if crate::gsi::is_game_placeholder(key) {
        return crate::gsi::placeholder_value(key);
    }
    if crate::media_session::is_media_placeholder(key) {
        return crate::media_session::placeholder_value(key);
    }
    if crate::assistant::is_assistant_placeholder(key) {
        return crate::assistant::placeholder_value(key);
    }
    if CLOCK_KEYS.contains(&key) {
        let now = chrono::Local::now().naive_local();
        return Some(clock_value(key, now, sysinfo::System::uptime()));
    }
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let whole = |v: f32| format!("{:.0}", v);
    let mbit = |bytes_per_sec: f64| format!("{:.1}", bytes_per_sec * 8.0 / 1_000_000.0);
    let value = |f: fn(&SystemMetrics) -> Option<String>| metrics.and_then(f);

    Some(match key {
        "cpu" => value(|m| Some(format!("{:.0}", m.cpu_usage))),
        "cpu_temp" => metrics.and_then(|m| m.cpu_temperature).map(whole),
        "gpu" => metrics.and_then(|m| m.gpu_usage).map(whole),
        "gpu_temp" => metrics.and_then(|m| m.gpu_temperature).map(whole),
        "ram" => value(|m| {
            (m.memory_total > 0)
                .then(|| format!("{:.0}", m.memory_used as f64 / m.memory_total as f64 * 100.0))
        }),
        "ram_used" => value(|m| Some(format!("{:.1}", m.memory_used as f64 / GIB))),
        "ram_total" => value(|m| Some(format!("{:.1}", m.memory_total as f64 / GIB))),
        "disk" => value(|m| {
            // The system disk if there is one, else the first.
            m.disks
                .iter()
                .find(|d| d.mount_point.to_ascii_uppercase().starts_with("C:"))
                .or_else(|| m.disks.first())
                .map(|d| format!("{:.0}", d.usage_percent))
        }),
        "cpu_power" => metrics.and_then(|m| m.cpu_power).map(whole),
        "cpu_clock" => metrics.and_then(|m| m.cpu_clock).map(whole),
        "gpu_power" => metrics.and_then(|m| m.gpu_power).map(whole),
        "gpu_clock" => metrics.and_then(|m| m.gpu_clock).map(whole),
        "vram" => value(|m| match (m.vram_used, m.vram_total) {
            (Some(used), Some(total)) if total > 0.0 => Some(format!("{:.0}", used / total * 100.0)),
            _ => None,
        }),
        "vram_used" => metrics.and_then(|m| m.vram_used).map(|mb| format!("{:.1}", mb / 1024.0)),
        "fan_cpu" => metrics.and_then(|m| m.fan_cpu).map(whole),
        "fan_gpu" => metrics.and_then(|m| m.fan_gpu).map(whole),
        "fan_case" => metrics.and_then(|m| m.fan_case).map(whole),
        "fan_pump" => metrics.and_then(|m| m.fan_pump).map(whole),
        "net_down" => metrics.and_then(|m| m.net_down).map(mbit),
        "net_up" => metrics.and_then(|m| m.net_up).map(mbit),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system_metrics::DiskUsage;

    fn metrics() -> SystemMetrics {
        let gib = 1024 * 1024 * 1024;
        SystemMetrics {
            cpu_usage: 41.6,
            cpu_temperature: Some(55.2),
            gpu_usage: None,
            gpu_temperature: Some(61.0),
            memory_total: 16 * gib,
            memory_used: 4 * gib,
            disks: vec![
                DiskUsage {
                    name: "Data".into(),
                    mount_point: "D:\\".into(),
                    total_space: 100,
                    available_space: 90,
                    used_space: 10,
                    usage_percent: 10.0,
                },
                DiskUsage {
                    name: "System".into(),
                    mount_point: "C:\\".into(),
                    total_space: 100,
                    available_space: 25,
                    used_space: 75,
                    usage_percent: 75.0,
                },
            ],
            cpu_temperature_issue: None,
            ..Default::default()
        }
    }

    #[test]
    fn renders_sensor_and_network_placeholders() {
        let m = SystemMetrics {
            cpu_power: Some(65.4),
            cpu_clock: Some(4521.7),
            gpu_power: Some(212.0),
            gpu_clock: Some(2610.0),
            vram_used: Some(6144.0),
            vram_total: Some(12288.0),
            fan_cpu: Some(1180.0),
            fan_case: Some(840.0),
            fan_pump: Some(2101.0),
            net_down: Some(12_500_000.0),
            net_up: Some(50_000.0),
            ..metrics()
        };
        assert_eq!(render_template("{cpu_power}W {cpu_clock}", Some(&m)), "65W 4522");
        assert_eq!(render_template("{gpu_power}W {gpu_clock}", Some(&m)), "212W 2610");
        assert_eq!(render_template("{vram}% {vram_used}G", Some(&m)), "50% 6.0G");
        assert_eq!(render_template("{fan_cpu} {fan_gpu} {fan_case}", Some(&m)), "1180 -- 840");
        assert_eq!(render_template("{fan_pump}", Some(&m)), "2101");
        assert_eq!(render_template("{net_down}/{net_up}", Some(&m)), "100.0/0.4");
        // Without a total there is no percentage.
        let no_total = SystemMetrics { vram_total: None, ..m };
        assert_eq!(render_template("{vram}", Some(&no_total)), "--");
    }

    #[test]
    fn clock_values() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 3, 7).unwrap().and_hms_opt(21, 5, 9).unwrap();
        let at = |key| clock_value(key, now, 0).unwrap();
        assert_eq!(at("time"), "21:05");
        assert_eq!(at("time_us"), "9:05");
        assert_eq!(at("date"), "07.03");
        assert_eq!(at("date_us"), "03/07");
        assert_eq!(clock_value("uptime", now, 3 * 3600 + 7 * 60).unwrap(), "3:07");
        assert_eq!(clock_value("uptime", now, 2 * 86_400 + 4 * 3600 + 12 * 60).unwrap(), "2d 04:12");
        assert_eq!(clock_value("cpu", now, 0), None);
        // Real clock: always filled in, never "--".
        assert!(!render_template("{time} {date} {uptime}", None).contains("--"));
    }

    #[test]
    fn renders_known_placeholders() {
        let m = metrics();
        assert_eq!(render_template("CPU {cpu}% {cpu_temp}C", Some(&m)), "CPU 42% 55C");
        assert_eq!(render_template("{ram}% {ram_used}/{ram_total}G", Some(&m)), "25% 4.0/16.0G");
        assert_eq!(render_template("GPU {gpu_temp}°", Some(&m)), "GPU 61°");
        assert_eq!(render_template("C: {disk}%", Some(&m)), "C: 75%");
    }

    #[test]
    fn missing_values_show_dashes() {
        assert_eq!(render_template("GPU {gpu}%", Some(&metrics())), "GPU --%");
        assert_eq!(render_template("{cpu}/{ram}", None), "--/--");
    }

    #[test]
    fn unknown_or_unclosed_braces_are_kept() {
        let m = metrics();
        assert_eq!(render_template("{foo} {cpu}", Some(&m)), "{foo} 42");
        assert_eq!(render_template("a {cpu", Some(&m)), "a {cpu");
        assert_eq!(render_template("{{cpu}}", Some(&m)), "{42}");
        assert_eq!(render_template("plain", Some(&m)), "plain");
    }

    #[test]
    fn game_placeholders_skip_metrics() {
        assert!(!uses_metrics("K {dota_kills}"));
        assert!(!uses_metrics("HP {cs2_hp}"));
        assert!(uses_metrics("{dota_kills} {cpu}"));
        assert!(uses_metrics("{cs2_hp} {cpu}"));
        assert!(!uses_metrics("plain"));
        assert!(!uses_metrics("{time} {date} {uptime}"));
        assert!(uses_metrics("{time} {net_down}"));
        assert_eq!(render_template("{dota_nope}", None), "{dota_nope}");
        assert_eq!(render_template("{cs2_nope}", None), "{cs2_nope}");
    }

    #[test]
    fn detects_known_placeholders() {
        assert!(is_known_placeholder("cpu"));
        assert!(is_known_placeholder("gpu_temp"));
        assert!(is_known_placeholder("time"));
        assert!(is_known_placeholder("dota_kills"));
        assert!(is_known_placeholder("cs2_hp"));
        assert!(is_known_placeholder("media_title"));
        assert!(!is_known_placeholder("unknown_key"));
        assert!(has_live_placeholder("CPU: {cpu}%"));
        assert!(has_live_placeholder("{{cpu}}"));
        assert!(has_live_placeholder("{time}"));
        assert!(!has_live_placeholder("Hello world"));
        assert!(!has_live_placeholder("{not_a_key}"));
        assert!(!has_live_placeholder("unclosed {cpu"));
    }

    #[test]
    fn media_placeholders_skip_metrics_and_render() {
        assert!(!uses_metrics("{media_title}"));
        assert!(!uses_metrics("{media_artist}"));
        assert!(!uses_metrics("{media_status}"));
        assert!(uses_metrics("{media_title} {cpu}"));

        crate::media_session::set_test_snapshot(crate::media_session::MediaSessionInfo {
            supported: true,
            active: true,
            status: crate::media_session::MediaPlaybackStatus::Paused,
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up".into(),
            app_name: "Chrome".into(),
            app_id: "chrome.exe".into(),
            ..Default::default()
        });
        assert_eq!(
            render_template("{media_status}: {media_title} - {media_artist}", None),
            "PAUSED: Midnight City - M83"
        );
    }

    #[test]
    fn parses_get_paths_and_routes() {
        assert_eq!(
            request_path("GET /text/192.168.1.5/2/7?x=1 HTTP/1.1\r\nHost: a\r\n\r\n"),
            Some("/text/192.168.1.5/2/7")
        );
        assert_eq!(request_path("POST / HTTP/1.1\r\n\r\n"), None);
        assert_eq!(
            parse_route("/bg/192.168.1.5/0/3.gif"),
            Some(Route::Background { ip: "192.168.1.5".into(), screen: 0 })
        );
        assert_eq!(
            parse_route("/text/192.168.1.5/4/12"),
            Some(Route::Text { ip: "192.168.1.5".into(), screen: 4, id: 12 })
        );
        assert_eq!(parse_route("/bg/192.168.1.5/0/3.png"), None);
        assert_eq!(parse_route("/text/192.168.1.5/x/1"), None);
        assert_eq!(parse_route("/"), None);
    }

    #[tokio::test]
    async fn serves_only_the_device_that_owns_the_screen() {
        let ip = "10.9.8.7";
        lock(screens()).insert(
            (ip.to_string(), 1),
            LiveScreen {
                gif: vec![1, 2, 3],
                version: 1,
                templates: HashMap::new(),
                texts: Vec::new(),
                sent_at: Instant::now(),
                last_fetch: None,
            },
        );

        let own = respond("/bg/10.9.8.7/1/1.gif", ip.parse().unwrap()).await;
        assert_eq!((own.status, own.body), (200, vec![1, 2, 3]));
        assert_eq!(get_live_screen_idle(ip.into()), vec![None, Some(0), None, None, None]);

        let other = respond("/bg/10.9.8.7/1/1.gif", "10.9.8.6".parse().unwrap()).await;
        assert_eq!(other.status, 403);

        forget(ip, 1);
        let gone = respond("/bg/10.9.8.7/1/1.gif", ip.parse().unwrap()).await;
        assert_eq!(gone.status, 404);
    }

    /// Manual check on a real Times Gate: sends a live screen to LCD 0 and keeps
    /// serving it for `DIVOOM_TEST_SECONDS` (default 40) while you look at it.
    /// Reads `DIVOOM_LOCAL_TOKEN` from the environment or `.env`.
    ///
    /// DIVOOM_TEST_IP=192.168.1.147 cargo test live_screen_on_device -- --ignored --nocapture
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn live_screen_on_device() {
        use base64::{engine::general_purpose, Engine as _};

        dotenvy::dotenv().ok();
        let ip = std::env::var("DIVOOM_TEST_IP").expect("set DIVOOM_TEST_IP");
        let token = std::env::var("DIVOOM_LOCAL_TOKEN").ok().and_then(|t| t.trim().parse().ok());
        crate::divoom_api::set_local_token(&ip, token);
        let seconds = std::env::var("DIVOOM_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(40);

        let mut bg = image::RgbImage::from_pixel(128, 128, image::Rgb([10, 30, 80]));
        for y in 96..128 {
            for x in 0..128 {
                bg.put_pixel(x, y, image::Rgb([40, 70, 70]));
            }
        }
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(bg)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageOutputFormat::Png)
            .unwrap();

        let text = |id, template: &str, y, font, color: &str| LiveText {
            id,
            template: template.into(),
            x: 6,
            y,
            width: 116,
            font,
            color: color.into(),
            align: 1,
        };
        send_live_screen(
            ip,
            0,
            general_purpose::STANDARD.encode(png),
            vec![
                text(1, "CPU {cpu}% {cpu_temp}C", 16, 4, "#00FF00"),
                text(2, "RAM {ram}% {ram_used}G", 48, 32, "#FFFFFF"),
                text(3, "GPU {gpu}% {gpu_temp}C", 104, 4, "#FFFF00"),
            ],
            None,
        )
        .await
        .unwrap();
        println!("live screen sent, serving for {} s", seconds);
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }

    #[test]
    fn wire_items_use_one_based_text_ids_even_when_input_starts_at_zero() {
        let texts = vec![
            LiveText {
                id: 0,
                template: "CPU {cpu}%".into(),
                x: 4,
                y: 4,
                width: 124,
                font: 4,
                color: "#FFFFFF".into(),
                align: 1,
            },
            LiveText {
                id: 1,
                template: "{time}".into(),
                x: 4,
                y: 22,
                width: 124,
                font: 4,
                color: "#FFFFFF".into(),
                align: 1,
            },
        ];
        let (templates, items) = build_wire_items("http://10.0.0.2:47630", "10.0.0.5", 2, &texts);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].text_id, 1);
        assert_eq!(items[0].url, "http://10.0.0.2:47630/text/10.0.0.5/2/1");
        assert_eq!(items[1].text_id, 2);
        assert_eq!(items[1].url, "http://10.0.0.2:47630/text/10.0.0.5/2/2");
        assert_eq!(templates.get(&1).map(String::as_str), Some("CPU {cpu}%"));
        assert_eq!(templates.get(&2).map(String::as_str), Some("{time}"));
        assert!(!templates.contains_key(&0));
    }

    #[test]
    fn background_is_a_128px_gif() {
        let gif = encode_gif(DynamicImage::new_rgb8(64, 32)).unwrap();
        assert_eq!(&gif[..6], b"GIF89a");
        assert_eq!(u16::from_le_bytes([gif[6], gif[7]]), 128);
        assert_eq!(u16::from_le_bytes([gif[8], gif[9]]), 128);
    }

    #[test]
    fn animated_background_preserves_multiple_frames() {
        use base64::{engine::general_purpose, Engine as _};
        let mut raw = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut raw);
            let frames = [[255, 0, 0, 255], [0, 0, 255, 255]].into_iter().map(|c| {
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(16, 16, image::Rgba(c)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(100, 1),
                )
            });
            enc.encode_frames(frames).unwrap();
        }
        let b64 = format!("data:image/gif;base64,{}", general_purpose::STANDARD.encode(&raw));
        let encoded = encode_background_gif(&b64, None).unwrap();
        assert_eq!(&encoded[..6], b"GIF89a");
        let anim = gif_frames::decode_gif_frames(&encoded, None, LCD_SIZE).unwrap();
        assert_eq!(anim.frames.len(), 2);
        assert_eq!(anim.frames[0].rgba.dimensions(), (128, 128));
    }

    /// Manual check on a real Times Gate: sends an animated GIF background with
    /// live texts to LCD 1 (or `DIVOOM_TEST_SCREEN`) and logs whether the device
    /// fetches the background and text endpoints.
    ///
    /// DIVOOM_TEST_IP=192.168.1.147 cargo test animated_live_screen_on_device -- --ignored --nocapture
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn animated_live_screen_on_device() {
        use base64::{engine::general_purpose, Engine as _};

        dotenvy::dotenv().ok();
        let ip = std::env::var("DIVOOM_TEST_IP").expect("set DIVOOM_TEST_IP");
        let screen: u32 = std::env::var("DIVOOM_TEST_SCREEN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let token = std::env::var("DIVOOM_LOCAL_TOKEN").ok().and_then(|t| t.trim().parse().ok());
        crate::divoom_api::set_local_token(&ip, token);
        let seconds: u64 = std::env::var("DIVOOM_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12);

        let colors = [
            [15, 30, 80, 255],
            [20, 60, 90, 255],
            [30, 90, 70, 255],
            [60, 70, 30, 255],
            [80, 30, 60, 255],
            [45, 25, 90, 255],
        ];
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            let frames = colors.iter().enumerate().map(|(i, &c)| {
                let mut img = image::RgbaImage::from_pixel(128, 128, image::Rgba(c));
                let bar_y = 70 + (i as u32) * 6;
                for y in bar_y..(bar_y + 6).min(128) {
                    for x in 10..118 {
                        img.put_pixel(x, y, image::Rgba([255, 220, 80, 255]));
                    }
                }
                image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(200, 1))
            });
            enc.encode_frames(frames).unwrap();
        }
        let gif_url = format!("data:image/gif;base64,{}", general_purpose::STANDARD.encode(&gif));

        if let Ok(dump_path) = std::env::var("DIVOOM_DUMP_GIF") {
            let encoded = encode_background_gif(&gif_url, None).unwrap();
            std::fs::write(&dump_path, &encoded).unwrap();
            println!("dumped {} bytes to {}", encoded.len(), dump_path);
            return;
        }

        send_live_screen(
            ip.clone(),
            screen,
            gif_url,
            vec![
                LiveText {
                    id: 1,
                    template: "CPU {cpu}%".into(),
                    x: 8,
                    y: 12,
                    width: 112,
                    font: 4,
                    color: "#00FF00".into(),
                    align: 1,
                },
                LiveText {
                    id: 2,
                    template: "{time}".into(),
                    x: 8,
                    y: 38,
                    width: 112,
                    font: 32,
                    color: "#FFFFFF".into(),
                    align: 1,
                },
            ],
            None,
        )
        .await
        .unwrap();

        println!("animated_live_screen_on_device sent to screen {}, serving for {} s", screen, seconds);
        for tick in 0..seconds {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let fetched = lock(screens())
                .get(&(ip.clone(), screen))
                .and_then(|s| s.last_fetch)
                .is_some();
            if tick % 3 == 0 || tick + 1 == seconds {
                println!("t={}s device_fetched={}", tick + 1, fetched);
            }
        }
    }
}
