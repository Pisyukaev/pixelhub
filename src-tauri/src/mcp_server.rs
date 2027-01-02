//! Optional, token-protected built-in MCP (Model Context Protocol) server (#75)
//! using Streamable HTTP on `127.0.0.1` only.
//!
//! Off by default: when disabled, no socket is bound. Uses one unified
//! `DeviceProfile` + rendering pipeline across all Divoom devices (Times Gate,
//! AstroToo, Pixoo 64/32/16/Max/Mini, Ditoo*, and future models), differing
//! only by capabilities and transport adapter.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::io::Cursor;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::Duration;

use base64::{engine::general_purpose, Engine as _};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageEncoder, ImageOutputFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::app_settings::{self, McpServerSettings};
use crate::astrotoo_protocol::AstroTooClockItem;
use crate::device_commands::AmbientLight;
use crate::divoom_protocol::{AMBIENT_EFFECT_COUNT, PC_MONITOR_CLOCK_ID};
use crate::draw_commands::{
    download_image_bytes, fit_image_to_canvas, send_image_bytes, send_pixoo_image_bytes, ImageFit,
};
use crate::live_screen::{
    self, has_live_placeholder, LiveText, KNOWN_DEVICE_FONTS, METRIC_PLACEHOLDER_KEYS,
};
use crate::local_api::{
    self, constant_time_eq, generate_token, read_http_request, ApiDeviceInfo, HttpRequest,
    ReadRequestError,
};

pub const MCP_AMBIENT_LIGHT_EVENT: &str = "mcp-ambient-light-updated";

const MIN_PORT: u16 = 1024;
const MAX_LOCAL_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_SESSIONS: usize = 256;
const MAX_LIVE_TEXTS: usize = 20;
const MAX_SHAPES: usize = 50;
const MAX_PREVIEW_SIDE: u32 = 240;
const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];
const FALLBACK_PROTOCOL_VERSION: &str = "2025-03-26";
const SERVER_INSTRUCTIONS: &str = "PixelHub controls all local Divoom devices (Times Gate 5x128x128, AstroToo 480x480, Pixoo 64/32/16/Max/Mini, Ditoo*, and other Wi-Fi Divoom models) through one unified toolset and reads PC metrics. Tools send_screen_text and send_screen_image return a PNG preview image by default so you can inspect your layout and refine it. By default screen sends are temporary; pass save: true to persist them in PixelHub so they survive restarts. Times Gate supports live placeholders ({cpu}, {gpu_temp}, {time}, ...) that stop updating when PixelHub is closed; AstroToo supports native astrotoo_items watchface widgets; Pixoo/Ditoo render placeholders as a snapshot at send time.";

const AMBIENT_EFFECT_NAMES: [&str; 12] = [
    "pastel_flow",
    "red",
    "rainbow_wave",
    "color_cycle",
    "breathing",
    "solid",
    "color_sparks",
    "color_shimmer",
    "running_light",
    "pulse",
    "party",
    "flicker",
];

// ---------------------------------------------------------------------------
// Unified Device Profile
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceFamily {
    TimesGate,
    AstroToo,
    Pixoo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeviceProfile {
    pub(crate) family: DeviceFamily,
    pub(crate) screen_count: u32,
    pub(crate) canvas_size: u32,
    pub(crate) supports_live_text: bool,
    pub(crate) supports_ambient_light: bool,
    pub(crate) supports_pc_monitor: bool,
    pub(crate) supports_watchface_items: bool,
}

pub(crate) fn device_profile(device_type: &str) -> DeviceProfile {
    match device_type.trim() {
        "Times Gate" | "" => DeviceProfile {
            family: DeviceFamily::TimesGate,
            screen_count: 5,
            canvas_size: 128,
            supports_live_text: true,
            supports_ambient_light: true,
            supports_pc_monitor: true,
            supports_watchface_items: false,
        },
        "AstroToo" => DeviceProfile {
            family: DeviceFamily::AstroToo,
            screen_count: 1,
            canvas_size: 480,
            supports_live_text: false,
            supports_ambient_light: false,
            supports_pc_monitor: false,
            supports_watchface_items: true,
        },
        "Pixoo 32" | "Pixoo Max" | "Pixoo Mini" => DeviceProfile {
            family: DeviceFamily::Pixoo,
            screen_count: 1,
            canvas_size: 32,
            supports_live_text: false,
            supports_ambient_light: false,
            supports_pc_monitor: false,
            supports_watchface_items: false,
        },
        "Pixoo 16" | "Ditoo" | "Ditoo Plus" | "Ditoo Pro" => DeviceProfile {
            family: DeviceFamily::Pixoo,
            screen_count: 1,
            canvas_size: 16,
            supports_live_text: false,
            supports_ambient_light: false,
            supports_pc_monitor: false,
            supports_watchface_items: false,
        },
        // "Pixoo 64" and any future/unknown Wi-Fi Divoom device default to 64x64 Pixoo transport.
        _ => DeviceProfile {
            family: DeviceFamily::Pixoo,
            screen_count: 1,
            canvas_size: 64,
            supports_live_text: false,
            supports_ambient_light: false,
            supports_pc_monitor: false,
            supports_watchface_items: false,
        },
    }
}

// ---------------------------------------------------------------------------
// Public & IPC types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpServerStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub token: String,
    pub endpoint_url: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct McpServerSettingsUpdate {
    pub enabled: bool,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize)]
struct McpAmbientLightEvent {
    ip_address: String,
    light: AmbientLightPayload,
}

#[derive(Debug, Clone, Serialize)]
struct AmbientLightPayload {
    on: bool,
    brightness: u8,
    effect: u8,
    color: String,
}

struct ToolImage {
    base64: String,
    mime_type: &'static str,
}

// ---------------------------------------------------------------------------
// Global state & lifecycle
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ServerState {
    running: bool,
    error: Option<String>,
    shutdown_tx: Option<watch::Sender<bool>>,
    task: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct SessionStore {
    order: VecDeque<String>,
    ids: HashSet<String>,
}

impl SessionStore {
    fn create(&mut self) -> String {
        let id = generate_token();
        if self.ids.len() >= MAX_SESSIONS {
            if let Some(oldest) = self.order.pop_front() {
                self.ids.remove(&oldest);
            }
        }
        self.ids.insert(id.clone());
        self.order.push_back(id.clone());
        id
    }

    fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    fn remove(&mut self, id: &str) {
        if self.ids.remove(id) {
            self.order.retain(|x| x != id);
        }
    }
}

struct SharedState {
    config: RwLock<McpServerSettings>,
    sessions: Mutex<SessionStore>,
}

impl SharedState {
    fn new(config: McpServerSettings) -> Self {
        Self {
            config: RwLock::new(config),
            sessions: Mutex::new(SessionStore::default()),
        }
    }

    fn read_config(&self) -> McpServerSettings {
        self.config.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn write_config<R>(&self, f: impl FnOnce(&mut McpServerSettings) -> R) -> R {
        let mut guard = self.config.write().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    fn create_session(&self) -> String {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .create()
    }

    fn has_session(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    fn remove_session(&self, id: &str) {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }
}

static SHARED: LazyLock<Arc<SharedState>> =
    LazyLock::new(|| Arc::new(SharedState::new(McpServerSettings::default())));
static SERVER: LazyLock<tokio::sync::Mutex<ServerState>> =
    LazyLock::new(|| tokio::sync::Mutex::new(ServerState::default()));
static ASTROTOO_MCP_CLOCKS: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn build_status(config: &McpServerSettings, running: bool, error: Option<String>) -> McpServerStatus {
    McpServerStatus {
        enabled: config.enabled,
        running,
        port: config.port,
        token: config.token.clone(),
        endpoint_url: format!("http://127.0.0.1:{}/mcp", config.port),
        error,
    }
}

/// Loads persisted settings and starts the MCP listener only if `enabled` is true.
pub fn init() {
    let mut settings = app_settings::get_mcp_server_settings();
    if settings.enabled && settings.token.is_empty() {
        settings.token = generate_token();
        app_settings::save_mcp_server_settings(settings.clone());
    }
    let should_start = settings.enabled;
    SHARED.write_config(|cfg| *cfg = settings);
    if should_start {
        tauri::async_runtime::spawn(async {
            let _ = apply_server_state().await;
        });
    }
}

async fn stop_server_locked(state: &mut ServerState) {
    if let Some(tx) = state.shutdown_tx.take() {
        let _ = tx.send(true);
    }
    if let Some(task) = state.task.take() {
        let _ = task.await;
    }
    state.running = false;
    state.error = None;
}

async fn apply_server_state() -> (bool, Option<String>) {
    let mut state = SERVER.lock().await;
    stop_server_locked(&mut state).await;

    let config = SHARED.read_config();
    if !config.enabled {
        return (false, None);
    }

    let addr = format!("127.0.0.1:{}", config.port);
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(err) => {
            let msg = format!("Failed to bind {}: {}", addr, err);
            state.error = Some(msg.clone());
            return (false, Some(msg));
        }
    };

    let (tx, rx) = watch::channel(false);
    let task = tokio::spawn(serve_loop(
        listener,
        rx,
        Arc::clone(&SHARED),
        McpDevices::LocalApi,
        McpRpc::Tauri,
    ));
    state.shutdown_tx = Some(tx);
    state.task = Some(task);
    state.running = true;
    state.error = None;
    (true, None)
}

// ---------------------------------------------------------------------------
// Dependencies (for unit/integration tests)
// ---------------------------------------------------------------------------

type RpcFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

trait RpcExecutor: Send + Sync + Clone + 'static {
    fn call(&self, action: String, payload: Value) -> RpcFuture;
}

#[derive(Clone)]
enum McpRpc {
    Tauri,
    #[cfg(test)]
    Mock(Arc<dyn Fn(String, Value) -> RpcFuture + Send + Sync>),
}

impl RpcExecutor for McpRpc {
    fn call(&self, action: String, payload: Value) -> RpcFuture {
        match self {
            McpRpc::Tauri => Box::pin(local_api::call_webview_rpc_pub(action, payload)),
            #[cfg(test)]
            McpRpc::Mock(f) => f(action, payload),
        }
    }
}

trait DeviceProvider: Send + Sync + Clone + 'static {
    fn devices(&self) -> Vec<ApiDeviceInfo>;
    fn cloud_base_url(&self) -> &str {
        crate::divoom_protocol::CLOUD_BASE_URL
    }
}

#[derive(Clone)]
enum McpDevices {
    LocalApi,
    #[cfg(test)]
    Fixed(Arc<Vec<ApiDeviceInfo>>, String),
}

impl DeviceProvider for McpDevices {
    fn devices(&self) -> Vec<ApiDeviceInfo> {
        match self {
            McpDevices::LocalApi => local_api::current_devices(),
            #[cfg(test)]
            McpDevices::Fixed(list, _) => list.as_ref().clone(),
        }
    }

    fn cloud_base_url(&self) -> &str {
        match self {
            McpDevices::LocalApi => crate::divoom_protocol::CLOUD_BASE_URL,
            #[cfg(test)]
            McpDevices::Fixed(_, url) => url.as_str(),
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP server loop & responses
// ---------------------------------------------------------------------------

struct HttpResponse {
    status: u16,
    reason: &'static str,
    content_type: Option<&'static str>,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn json(status: u16, reason: &'static str, value: Value) -> Self {
        Self {
            status,
            reason,
            content_type: Some("application/json; charset=utf-8"),
            headers: Vec::new(),
            body: value.to_string().into_bytes(),
        }
    }

    fn empty(status: u16, reason: &'static str) -> Self {
        Self {
            status,
            reason,
            content_type: None,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut head = format!("HTTP/1.1 {} {}\r\n", self.status, self.reason);
        if let Some(ct) = self.content_type {
            head.push_str(&format!("Content-Type: {}\r\n", ct));
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
            self.body.len()
        ));
        for (name, val) in self.headers {
            head.push_str(&format!("{}: {}\r\n", name, val));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

async fn serve_loop<D: DeviceProvider, R: RpcExecutor>(
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
    shared: Arc<SharedState>,
    devices: D,
    rpc: R,
) {
    loop {
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => {
                        let shared_clone = Arc::clone(&shared);
                        let devices_clone = devices.clone();
                        let rpc_clone = rpc.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, shared_clone, devices_clone, rpc_clone).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }
}

async fn handle_connection<D: DeviceProvider, R: RpcExecutor>(
    mut stream: TcpStream,
    shared: Arc<SharedState>,
    devices: D,
    rpc: R,
) -> std::io::Result<()> {
    let response = match read_http_request(&mut stream).await {
        Ok(req) => route_http_request(&req, &shared, &devices, &rpc).await,
        Err(ReadRequestError::BadRequest(msg)) => {
            HttpResponse::json(400, "Bad Request", json!({ "error": msg }))
        }
        Err(ReadRequestError::PayloadTooLarge) => HttpResponse::json(
            413,
            "Payload Too Large",
            json!({ "error": "Request body exceeds limit" }),
        ),
        Err(ReadRequestError::Timeout) => {
            HttpResponse::json(408, "Request Timeout", json!({ "error": "Request timed out" }))
        }
        Err(ReadRequestError::Closed) => return Ok(()),
    };

    let _ = stream.write_all(&response.into_bytes()).await;
    let _ = stream.shutdown().await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Security checks
// ---------------------------------------------------------------------------

/// DNS rebinding protection: if `Origin` is sent, allow only loopback hosts.
pub(crate) fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else {
        return false;
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }

    if let Some(bracket_rest) = authority.strip_prefix('[') {
        let Some((host, after)) = bracket_rest.split_once(']') else {
            return false;
        };
        if host != "::1" {
            return false;
        }
        if after.is_empty() {
            return true;
        }
        return after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .is_some();
    }

    let (host, port_opt) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(p) = port_opt {
        if p.parse::<u16>().is_err() {
            return false;
        }
    }

    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

fn check_auth(req: &HttpRequest, expected_token: &str) -> bool {
    if expected_token.is_empty() {
        return false;
    }
    if let Some(auth) = req.headers.get("authorization") {
        let mut split = auth.splitn(2, ' ');
        if let (Some(scheme), Some(tok)) = (split.next(), split.next()) {
            if scheme.eq_ignore_ascii_case("bearer")
                && constant_time_eq(tok.trim().as_bytes(), expected_token.as_bytes())
            {
                return true;
            }
        }
    }
    if let Some(api_key) = req.headers.get("x-api-key") {
        if constant_time_eq(api_key.trim().as_bytes(), expected_token.as_bytes()) {
            return true;
        }
    }
    if let Some(tok) = req.query.get("token") {
        if constant_time_eq(tok.trim().as_bytes(), expected_token.as_bytes()) {
            return true;
        }
    }
    false
}

fn is_mcp_path(path: &str) -> bool {
    path == "/mcp" || path == "/mcp/"
}

async fn route_http_request<D: DeviceProvider, R: RpcExecutor>(
    req: &HttpRequest,
    shared: &SharedState,
    devices: &D,
    rpc: &R,
) -> HttpResponse {
    if let Some(origin) = req.headers.get("origin") {
        if !is_allowed_origin(origin) {
            return HttpResponse::json(
                403,
                "Forbidden",
                json!({ "error": "Origin not allowed; only loopback origins are accepted" }),
            );
        }
    }

    if !is_mcp_path(&req.path) {
        return HttpResponse::json(
            404,
            "Not Found",
            json!({ "error": "Unknown endpoint; use /mcp" }),
        );
    }

    if req.method == "OPTIONS" {
        return HttpResponse::empty(204, "No Content")
            .with_header("Allow", "POST, DELETE, OPTIONS")
            .with_header(
                "Access-Control-Allow-Headers",
                "Content-Type, Authorization, X-Api-Key, Mcp-Session-Id, Mcp-Protocol-Version",
            )
            .with_header("Access-Control-Allow-Methods", "POST, DELETE, OPTIONS");
    }

    let config = shared.read_config();
    if !check_auth(req, &config.token) {
        return HttpResponse::json(401, "Unauthorized", json!({ "error": "Unauthorized" }))
            .with_header("WWW-Authenticate", "Bearer");
    }

    let session_header = req
        .headers
        .get("mcp-session-id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match req.method.as_str() {
        "GET" => HttpResponse::json(
            405,
            "Method Not Allowed",
            json!({ "error": "SSE stream endpoint is not offered; use POST /mcp" }),
        )
        .with_header("Allow", "POST, DELETE, OPTIONS"),
        "DELETE" => {
            if let Some(sid) = session_header {
                shared.remove_session(&sid);
            }
            HttpResponse::empty(204, "No Content")
        }
        "POST" => handle_mcp_post(req, shared, session_header.as_deref(), devices, rpc).await,
        _ => HttpResponse::json(
            405,
            "Method Not Allowed",
            json!({ "error": "Method not allowed; use POST /mcp" }),
        )
        .with_header("Allow", "POST, DELETE, OPTIONS"),
    }
}

// ---------------------------------------------------------------------------
// JSON-RPC 2.0 / MCP protocol dispatch
// ---------------------------------------------------------------------------

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    })
}

fn tool_ok_with_images(value: Value, images: Vec<ToolImage>) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    let mut content = vec![json!({ "type": "text", "text": text })];
    for img in images {
        content.push(json!({
            "type": "image",
            "data": img.base64,
            "mimeType": img.mime_type,
        }));
    }
    json!({
        "content": content,
        "structuredContent": value,
        "isError": false,
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true,
    })
}

fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    if let Some(ver) = requested {
        if let Some(&matched) = SUPPORTED_PROTOCOL_VERSIONS.iter().find(|&&v| v == ver) {
            return matched;
        }
    }
    FALLBACK_PROTOCOL_VERSION
}

fn is_initialize_request(value: &Value) -> bool {
    value.get("method").and_then(Value::as_str) == Some("initialize")
}

async fn handle_mcp_post<D: DeviceProvider, R: RpcExecutor>(
    req: &HttpRequest,
    shared: &SharedState,
    session_id: Option<&str>,
    devices: &D,
    rpc: &R,
) -> HttpResponse {
    let Ok(parsed) = serde_json::from_slice::<Value>(&req.body) else {
        return HttpResponse::json(
            400,
            "Bad Request",
            jsonrpc_err(Value::Null, -32700, "Parse error: invalid JSON"),
        );
    };

    let contains_initialize = match &parsed {
        Value::Array(items) => items.iter().any(is_initialize_request),
        _ => is_initialize_request(&parsed),
    };
    if !contains_initialize {
        if let Some(sid) = session_id {
            if !shared.has_session(sid) {
                return HttpResponse::json(
                    404,
                    "Not Found",
                    json!({ "error": "Session not found; please re-initialize" }),
                );
            }
        }
    }

    let mut new_session_id: Option<String> = None;

    let response = match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                return HttpResponse::json(
                    400,
                    "Bad Request",
                    jsonrpc_err(Value::Null, -32600, "Invalid Request: empty batch"),
                );
            }
            let mut responses = Vec::new();
            for item in items {
                let (resp, sid) = dispatch_jsonrpc(item, shared, devices, rpc).await;
                if sid.is_some() {
                    new_session_id = sid;
                }
                if let Some(r) = resp {
                    responses.push(r);
                }
            }
            if responses.is_empty() {
                HttpResponse::empty(202, "Accepted")
            } else {
                HttpResponse::json(200, "OK", Value::Array(responses))
            }
        }
        single => {
            let (resp, sid) = dispatch_jsonrpc(single, shared, devices, rpc).await;
            new_session_id = sid;
            match resp {
                Some(r) => HttpResponse::json(200, "OK", r),
                None => HttpResponse::empty(202, "Accepted"),
            }
        }
    };

    match new_session_id {
        Some(sid) => response.with_header("Mcp-Session-Id", sid),
        None => response,
    }
}

async fn dispatch_jsonrpc<D: DeviceProvider, R: RpcExecutor>(
    msg: Value,
    shared: &SharedState,
    devices: &D,
    rpc: &R,
) -> (Option<Value>, Option<String>) {
    let Some(obj) = msg.as_object() else {
        return (Some(jsonrpc_err(Value::Null, -32600, "Invalid Request")), None);
    };

    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return match id {
            Some(id) => (Some(jsonrpc_err(id, -32600, "Missing 'method'")), None),
            None => (None, None),
        };
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    let Some(id) = id else {
        return (None, None);
    };

    match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            let version = negotiate_protocol_version(requested);
            let session_id = shared.create_session();
            let result = json!({
                "protocolVersion": version,
                "capabilities": {
                    "tools": {
                        "listChanged": false,
                    }
                },
                "serverInfo": {
                    "name": "pixelhub",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": SERVER_INSTRUCTIONS,
            });
            (Some(jsonrpc_ok(id, result)), Some(session_id))
        }
        "ping" => (Some(jsonrpc_ok(id, json!({}))), None),
        "tools/list" => (
            Some(jsonrpc_ok(id, json!({ "tools": tool_definitions() }))),
            None,
        ),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return (Some(jsonrpc_err(id, -32602, "Missing tool 'name'")), None);
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v @ Value::Object(_)) => v.clone(),
                Some(_) => {
                    return (
                        Some(jsonrpc_err(id, -32602, "'arguments' must be an object")),
                        None,
                    );
                }
            };
            let call_result = execute_tool(name, &args, devices, rpc).await;
            (Some(jsonrpc_ok(id, call_result)), None)
        }
        _ => (
            Some(jsonrpc_err(
                id,
                -32601,
                format!("Method not found: {}", method),
            )),
            None,
        ),
    }
}

// ---------------------------------------------------------------------------
// Tool definitions (JSON Schema)
// ---------------------------------------------------------------------------

fn text_item_schema() -> Value {
    let mut props = Map::new();
    props.insert("text".into(), json!({ "type": "string" }));
    props.insert("color".into(), json!({ "type": "string" }));
    props.insert("x".into(), json!({ "type": "integer", "minimum": 0 }));
    props.insert("y".into(), json!({ "type": "integer", "minimum": 0 }));
    props.insert("width".into(), json!({ "type": "integer", "minimum": 1 }));
    props.insert("font".into(), json!({ "description": "Live text: device font ID [4,2,32,52,20,18]. Static text: font ID or name." }));
    props.insert("font_size".into(), json!({ "type": "integer", "minimum": 4, "maximum": 280 }));
    props.insert("align".into(), json!({ "description": "left | center | right (or 1 | 2 | 3). Live texts ignore align." }));
    props.insert("valign".into(), json!({ "type": "string", "enum": ["top", "middle", "bottom"] }));
    props.insert("bold".into(), json!({ "type": "boolean" }));
    json!({
        "type": "object",
        "properties": Value::Object(props),
        "required": ["text"],
        "additionalProperties": false
    })
}

fn shape_item_schema() -> Value {
    json!({
        "type": "object",
        "description": "Vector primitive: rect, line, circle, progress_bar, or gradient.",
        "properties": {
            "type": { "type": "string", "enum": ["rect", "line", "circle", "progress_bar", "gradient"] },
            "x": { "type": "number" },
            "y": { "type": "number" },
            "width": { "type": "number" },
            "height": { "type": "number" },
            "x1": { "type": "number" },
            "y1": { "type": "number" },
            "x2": { "type": "number" },
            "y2": { "type": "number" },
            "cx": { "type": "number" },
            "cy": { "type": "number" },
            "radius": { "type": "number" },
            "fill": { "type": "string" },
            "stroke": { "type": "string" },
            "stroke_width": { "type": "number" },
            "color": { "type": "string" },
            "value": { "type": "number" },
            "max": { "type": "number" },
            "track": { "type": "string" },
            "from": { "type": "string" },
            "to": { "type": "string" },
            "direction": { "type": "string", "enum": ["vertical", "horizontal", "diagonal"] },
            "opacity": { "type": "number", "minimum": 0, "maximum": 1 }
        },
        "required": ["type"]
    })
}

fn send_screen_text_tool() -> Value {
    let mut props = Map::new();
    props.insert("screen_index".into(), json!({ "type": "integer", "minimum": 0, "maximum": 4, "default": 0, "description": "Screen index (0..4 on Times Gate, 0 on single-screen devices)." }));
    props.insert("device".into(), json!({ "type": "string", "description": "Device IP, name, or cloud DeviceId." }));
    props.insert("background".into(), json!({ "type": "string", "default": "#000000", "description": "Background: #rrggbb/#rgb, 'current' (saved image), http(s):// URL, data:image/... base64, or local image file path." }));
    props.insert("background_path".into(), json!({ "type": "string", "description": "Optional local image file path shorthand for background." }));
    props.insert("scrim".into(), json!({ "description": "Dark overlay over image backgrounds: false to disable, or opacity 0..1.", "oneOf": [{ "type": "boolean" }, { "type": "number", "minimum": 0, "maximum": 1 }] }));
    props.insert("shapes".into(), json!({ "type": "array", "maxItems": 50, "description": "Graphic primitives drawn beneath texts (rect, line, circle, progress_bar, gradient).", "items": shape_item_schema() }));
    props.insert("text".into(), json!({ "type": "string", "description": "Single text shorthand (optional when shapes or astrotoo_items are provided)." }));
    props.insert("color".into(), json!({ "type": "string", "description": "Hex text color for shorthand 'text' (default #ffffff)." }));
    props.insert("x".into(), json!({ "type": "integer", "minimum": 0, "description": "X position for shorthand 'text'." }));
    props.insert("y".into(), json!({ "type": "integer", "minimum": 0, "description": "Y position for shorthand 'text'." }));
    props.insert("width".into(), json!({ "type": "integer", "minimum": 1, "description": "Box width for live shorthand 'text'." }));
    props.insert("font".into(), json!({ "description": "Live text: device font ID [4,2,32,52,20,18]. Static text: font ID or name." }));
    props.insert("font_size".into(), json!({ "type": "integer", "minimum": 4, "maximum": 280, "description": "Font size in px for static text." }));
    props.insert("align".into(), json!({ "description": "left | center | right (or 1 | 2 | 3). Live texts ignore align." }));
    props.insert("valign".into(), json!({ "type": "string", "enum": ["top", "middle", "bottom"] }));
    props.insert("bold".into(), json!({ "type": "boolean" }));
    props.insert("texts".into(), json!({ "type": "array", "maxItems": 20, "description": "Multiple static and/or live texts on the screen.", "items": text_item_schema() }));
    props.insert("astrotoo_items".into(), json!({ "type": "array", "description": "Native AstroToo watchface elements (disp 4=HH:MM, 153=date, 49=text, etc.). AstroToo only." }));
    props.insert("watchface_name".into(), json!({ "type": "string", "description": "Optional watchface name for AstroToo (default 'PixelHub MCP')." }));
    props.insert("clock_id".into(), json!({ "type": "integer", "minimum": 1, "description": "Optional existing AstroToo ClockId to patch in place." }));
    props.insert("save".into(), json!({ "type": "boolean", "default": false, "description": "If true, persist this screen/watchface in PixelHub so it survives restarts." }));
    props.insert("include_preview".into(), json!({ "type": "boolean", "default": true, "description": "If true (default), return a rendered PNG preview image in MCP content." }));

    json!({
        "name": "send_screen_text",
        "title": "Send Screen Text",
        "description": "Compose and display text, vector shapes, live metrics, and/or AstroToo watchface widgets on ANY Divoom device (Times Gate 128x128, AstroToo 480x480, Pixoo 64/32/16, Ditoo*, etc.). Returns a PNG preview image by default so you can inspect and refine the layout. Pass save: true to persist in PixelHub.",
        "inputSchema": {
            "type": "object",
            "properties": Value::Object(props),
            "additionalProperties": false
        },
        "annotations": {
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }
    })
}

fn send_screen_image_tool() -> Value {
    let mut props = Map::new();
    props.insert("screen_index".into(), json!({ "type": "integer", "minimum": 0, "maximum": 4, "default": 0, "description": "Screen index (0..4 on Times Gate, 0 on single-screen devices)." }));
    props.insert("url".into(), json!({ "type": "string", "description": "HTTP(S) URL to an image or GIF (provide one of url, path, or data)." }));
    props.insert("path".into(), json!({ "type": "string", "description": "Local file path to an image or GIF (provide one of url, path, or data)." }));
    props.insert("data".into(), json!({ "type": "string", "description": "Inline base64 or data:image/... URL (provide one of url, path, or data)." }));
    props.insert("fit".into(), json!({ "type": "string", "enum": ["cover", "contain", "stretch"], "default": "cover", "description": "Resize mode for static images." }));
    props.insert("device".into(), json!({ "type": "string", "description": "Device IP, name, or cloud DeviceId." }));
    props.insert("watchface_name".into(), json!({ "type": "string", "description": "Optional watchface name for AstroToo." }));
    props.insert("clock_id".into(), json!({ "type": "integer", "minimum": 1, "description": "Optional existing AstroToo ClockId to patch in place." }));
    props.insert("save".into(), json!({ "type": "boolean", "default": false, "description": "If true, persist the image in PixelHub so it survives restarts." }));
    props.insert("include_preview".into(), json!({ "type": "boolean", "default": true, "description": "If true (default), return a PNG preview image in MCP content." }));

    json!({
        "name": "send_screen_image",
        "title": "Send Screen Image",
        "description": "Send an image or animated GIF (from url, local path, or inline base64 data) to ANY Divoom device, automatically resized to its native canvas size (128/480/64/32/16). Returns a PNG preview by default. Pass save: true to persist in PixelHub.",
        "inputSchema": {
            "type": "object",
            "properties": Value::Object(props),
            "additionalProperties": false
        },
        "annotations": {
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": true
        }
    })
}

fn tool_definitions() -> Value {
    Value::Array(vec![
        json!({
            "name": "list_devices",
            "title": "List Devices",
            "description": "List known Divoom devices with IP, model, online status, screen_count, canvas_size, and capability flags (supports_live_text, supports_ambient_light, supports_pc_monitor, supports_watchface_items, supports_save_screen).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "probe": { "type": "boolean", "description": "Actively check each device on the LAN (default true).", "default": true }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "get_device_screens",
            "title": "Get Device Screens",
            "description": "Inspect what is currently shown on a device (Times Gate, AstroToo, Pixoo/Ditoo). Set include_preview: true to receive PNG preview image(s) in MCP content.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "device": { "type": "string", "description": "Device IP, name, or cloud DeviceId." },
                    "screen_index": { "type": "integer", "minimum": 0, "maximum": 4, "description": "Optional single screen index filter." },
                    "include_cloud_dials": { "type": "boolean", "default": true, "description": "Query the Divoom cloud for dial IDs and names (Times Gate)." },
                    "include_preview": { "type": "boolean", "default": false, "description": "Return PNG preview image(s) as MCP image content." }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "get_system_metrics",
            "title": "Get System Metrics",
            "description": "Read current PC metrics collected by PixelHub (CPU, GPU, temperatures, power, clocks, RAM, VRAM, disks, fans, network speeds) and list live placeholders usable in send_screen_text.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "set_brightness",
            "title": "Set Brightness",
            "description": "Set screen brightness (0–100) on any Divoom device.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "brightness": { "type": "integer", "minimum": 0, "maximum": 100 },
                    "device": { "type": "string" }
                },
                "required": ["brightness"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "set_screen_power",
            "title": "Set Screen Power",
            "description": "Turn a Divoom device's screen on or off.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "on": { "type": "boolean" },
                    "device": { "type": "string" }
                },
                "required": ["on"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "set_ambient_light",
            "title": "Set Ambient Light",
            "description": "Control the Times Gate's ambient RGB light (all zones). Color applies to effects: breathing (4), solid (5), running_light (8), pulse (9), flicker (11).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "on": { "type": "boolean", "default": true },
                    "brightness": { "type": "integer", "minimum": 0, "maximum": 100, "default": 100 },
                    "effect": { "oneOf": [{ "type": "string" }, { "type": "integer", "minimum": 0, "maximum": 11 }] },
                    "color": { "type": "string", "default": "#ffffff" },
                    "device": { "type": "string" }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }),
        send_screen_text_tool(),
        send_screen_image_tool(),
        json!({
            "name": "select_dial",
            "title": "Select Dial",
            "description": "Switch a device (or one Times Gate screen) to a Divoom dial / clock face by its numeric clock_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clock_id": { "type": "integer", "minimum": 1 },
                    "screen_index": { "type": "integer", "minimum": 0, "maximum": 4 },
                    "device": { "type": "string" }
                },
                "required": ["clock_id"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "set_pc_monitor",
            "title": "Set PC Monitor",
            "description": "Start or stop the PC Monitor dial (ClockId 625) streaming CPU/GPU/RAM/disk stats every 2 seconds on a Times Gate screen. Stops updating when PixelHub is closed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" },
                    "screen_index": { "type": "integer", "minimum": 0, "maximum": 4 },
                    "disk": { "type": "string" },
                    "device": { "type": "string" }
                },
                "required": ["enabled"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }),
    ])
}

// ---------------------------------------------------------------------------
// Helpers & validation
// ---------------------------------------------------------------------------

fn is_ipv4_or_host_port(value: &str) -> bool {
    value.parse::<Ipv4Addr>().is_ok() || value.parse::<SocketAddrV4>().is_ok()
}

fn find_device<'a>(devices: &'a [ApiDeviceInfo], selector: &str) -> Option<&'a ApiDeviceInfo> {
    let trimmed = selector.trim();
    devices.iter().find(|d| {
        d.ip_address == trimmed
            || d.name.eq_ignore_ascii_case(trimmed)
            || d.device_id
                .map(|id| id.to_string() == trimmed)
                .unwrap_or(false)
    })
}

fn resolve_device(
    devices: &[ApiDeviceInfo],
    selector: Option<&str>,
    prefer_times_gate: bool,
) -> Result<ApiDeviceInfo, String> {
    if let Some(sel) = selector.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = find_device(devices, sel) {
            return Ok(found.clone());
        }
        if is_ipv4_or_host_port(sel) {
            return Ok(ApiDeviceInfo {
                ip_address: sel.to_string(),
                name: sel.to_string(),
                device_type: String::new(),
                device_id: None,
            });
        }
        return Err(format!(
            "Device '{}' not found. Call list_devices to see known devices.",
            sel
        ));
    }

    if prefer_times_gate {
        if let Some(tg) = devices.iter().find(|d| d.device_type == "Times Gate") {
            return Ok(tg.clone());
        }
    }
    if let Some(first) = devices.first() {
        return Ok(first.clone());
    }

    Err("No target device available. Call list_devices to see known devices or pass 'device' (IP/name).".to_string())
}

fn normalize_hex_color_flexible(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix('#')
        .ok_or_else(|| format!("Invalid color '{}'; expected #rrggbb or #rgb", trimmed))?;
    if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::with_capacity(7);
        out.push('#');
        for ch in hex.chars() {
            let low = ch.to_ascii_lowercase();
            out.push(low);
            out.push(low);
        }
        return Ok(out);
    }
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(format!("#{}", hex.to_ascii_lowercase()));
    }
    Err(format!(
        "Invalid color '{}'; expected #rrggbb or #rgb",
        trimmed
    ))
}

fn parse_ambient_effect(value: Option<&Value>) -> Result<u8, String> {
    let Some(v) = value else {
        return Ok(5);
    };
    if let Some(n) = v.as_i64() {
        if (0..AMBIENT_EFFECT_COUNT as i64).contains(&n) {
            return Ok(n as u8);
        }
        return Err(format!(
            "Ambient light effect index must be 0..={}, got {}",
            AMBIENT_EFFECT_COUNT - 1,
            n
        ));
    }
    if let Some(s) = v.as_str() {
        let normalized = s.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        if let Some(idx) = AMBIENT_EFFECT_NAMES
            .iter()
            .position(|&name| name == normalized || name.replace('_', "") == normalized)
        {
            return Ok(idx as u8);
        }
        return Err(format!(
            "Unknown ambient light effect '{}'. Valid names: {} (or index 0..11).",
            s,
            AMBIENT_EFFECT_NAMES.join(", ")
        ));
    }
    Err("Field 'effect' must be an effect name string or integer 0..11".to_string())
}

fn parse_screen_index_for_profile(
    args: &Value,
    profile: DeviceProfile,
    default_zero: bool,
) -> Result<Option<u32>, String> {
    let Some(v) = args.get("screen_index") else {
        return Ok(if default_zero { Some(0) } else { None });
    };
    if v.is_null() {
        return Ok(if default_zero { Some(0) } else { None });
    }
    let Some(n) = v.as_i64() else {
        return Err("Field 'screen_index' must be an integer".to_string());
    };
    if n < 0 || n >= profile.screen_count as i64 {
        return Err(format!(
            "Invalid screen_index {}: this device has {} screen(s) indexed 0..{}",
            n,
            profile.screen_count,
            profile.screen_count - 1
        ));
    }
    Ok(Some(n as u32))
}

fn parse_align(value: Option<&Value>) -> Result<Option<&'static str>, String> {
    let Some(v) = value else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    if let Some(n) = v.as_i64() {
        return match n {
            1 => Ok(Some("left")),
            2 => Ok(Some("center")),
            3 => Ok(Some("right")),
            _ => Err(format!(
                "Invalid align {}: expected 'left' (1), 'center' (2), or 'right' (3)",
                n
            )),
        };
    }
    if let Some(s) = v.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "left" => Ok(Some("left")),
            "center" => Ok(Some("center")),
            "right" => Ok(Some("right")),
            other => Err(format!(
                "Invalid align '{}': expected 'left', 'center', or 'right'",
                other
            )),
        };
    }
    Err("Field 'align' must be 'left', 'center', 'right' (or 1, 2, 3)".to_string())
}

fn parse_fit(raw: Option<&str>) -> Result<ImageFit, String> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("cover") => Ok(ImageFit::Cover),
        Some("contain") => Ok(ImageFit::Contain),
        Some("stretch") => Ok(ImageFit::Stretch),
        Some(other) => Err(format!(
            "Invalid fit '{}'; expected 'cover', 'contain', or 'stretch'",
            other
        )),
    }
}

fn parse_hex_rgb(hex: &str) -> Result<[u8; 3], String> {
    let normalized = normalize_hex_color_flexible(hex)?;
    let r = u8::from_str_radix(&normalized[1..3], 16).map_err(|e| e.to_string())?;
    let g = u8::from_str_radix(&normalized[3..5], 16).map_err(|e| e.to_string())?;
    let b = u8::from_str_radix(&normalized[5..7], 16).map_err(|e| e.to_string())?;
    Ok([r, g, b])
}

fn encode_solid_png_bytes(hex: &str, size: u32) -> Result<Vec<u8>, String> {
    let [r, g, b] = parse_hex_rgb(hex)?;
    let img = RgbaImage::from_pixel(size, size, Rgba([r, g, b, 255]));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageOutputFormat::Png)
        .map_err(|e| format!("Failed to encode background PNG: {}", e))?;
    Ok(out.into_inner())
}

#[cfg(test)]
fn solid_png_data_url(hex: &str, size: u32) -> Result<String, String> {
    let bytes = encode_solid_png_bytes(hex, size)?;
    Ok(format!(
        "data:image/png;base64,{}",
        general_purpose::STANDARD.encode(bytes)
    ))
}

fn decode_base64_raw_bytes(data: &str) -> Result<Vec<u8>, String> {
    let b64 = data.split_once(";base64,").map_or(data, |(_, rest)| rest);
    general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("Invalid base64 image data: {}", e))
}

fn encode_preview_png_b64(img: &DynamicImage, max_side: u32) -> Result<String, String> {
    let resized = if img.width() > max_side || img.height() > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Lanczos3)
    } else {
        img.clone()
    };
    let mut out = Cursor::new(Vec::new());
    resized
        .write_to(&mut out, ImageOutputFormat::Png)
        .map_err(|e| format!("Failed to encode preview PNG: {}", e))?;
    Ok(general_purpose::STANDARD.encode(out.into_inner()))
}

fn data_url_to_preview_png_b64(data_url: &str, max_side: u32) -> Option<String> {
    let bytes = decode_base64_raw_bytes(data_url).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    encode_preview_png_b64(&img, max_side).ok()
}

fn encode_jpeg_preview_bytes(img: &DynamicImage, side: u32) -> Result<Vec<u8>, String> {
    let rgb = img
        .resize_exact(side, side, image::imageops::FilterType::Lanczos3)
        .to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new(&mut out)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ColorType::Rgb8)
        .map_err(|e| format!("Failed to encode JPEG preview: {}", e))?;
    Ok(out)
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else {
        "image/png"
    }
}

async fn read_local_image_bytes(path_str: &str) -> Result<Vec<u8>, String> {
    let p = Path::new(path_str);
    let meta = tokio::fs::metadata(p)
        .await
        .map_err(|e| format!("Failed to access image file '{}': {}", path_str, e))?;
    if !meta.is_file() {
        return Err(format!("Path '{}' is not a regular file", path_str));
    }
    if meta.len() > MAX_LOCAL_IMAGE_BYTES {
        return Err(format!(
            "Image file exceeds maximum size (10 MiB): {} bytes",
            meta.len()
        ));
    }
    tokio::fs::read(p)
        .await
        .map_err(|e| format!("Failed to read image file '{}': {}", path_str, e))
}

fn literal_text_outside_placeholders(template: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            break;
        };
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn extract_placeholder_keys(template: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let key = &after[..end];
        if crate::live_screen::is_known_placeholder(key) {
            keys.push(key.to_string());
        }
        rest = after;
    }
    keys
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round1_f32(v: f32) -> f64 {
    ((v as f64) * 10.0).round() / 10.0
}

fn validate_shapes(raw: Option<&Value>) -> Result<Vec<Value>, String> {
    let Some(v) = raw else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v
        .as_array()
        .ok_or_else(|| "Field 'shapes' must be an array".to_string())?;
    if arr.len() > MAX_SHAPES {
        return Err(format!("Too many shapes ({}); maximum is {}", arr.len(), MAX_SHAPES));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("Shape #{idx} must be an object"))?;
        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Shape #{idx} is missing string 'type'"))?;
        if !matches!(kind, "rect" | "line" | "circle" | "progress_bar" | "gradient") {
            return Err(format!(
                "Shape #{idx} has unsupported type '{kind}'; expected rect, line, circle, progress_bar, or gradient"
            ));
        }
        let mut normalized = obj.clone();
        for color_key in ["fill", "stroke", "color", "track", "from", "to"] {
            if let Some(cv) = obj.get(color_key).and_then(Value::as_str) {
                if !cv.trim().is_empty() {
                    let norm = normalize_hex_color_flexible(cv)
                        .map_err(|e| format!("Shape #{idx} '{color_key}': {e}"))?;
                    normalized.insert(color_key.to_string(), Value::String(norm));
                }
            }
        }
        if let Some(op) = obj.get("opacity").and_then(Value::as_f64) {
            if !(0.0..=1.0).contains(&op) {
                return Err(format!("Shape #{idx} opacity must be 0..1, got {op}"));
            }
        }
        if kind == "gradient" {
            if normalized.get("from").and_then(Value::as_str).is_none()
                || normalized.get("to").and_then(Value::as_str).is_none()
            {
                return Err(format!("Gradient shape #{idx} requires 'from' and 'to' hex colors"));
            }
            if let Some(dir) = normalized.get("direction").and_then(Value::as_str) {
                if !matches!(dir, "vertical" | "horizontal" | "diagonal") {
                    return Err(format!(
                        "Gradient shape #{idx} invalid direction '{dir}'; expected vertical, horizontal, or diagonal"
                    ));
                }
            }
        }
        if kind == "progress_bar" {
            let max = normalized.get("max").and_then(Value::as_f64).unwrap_or(100.0);
            if max <= 0.0 {
                return Err(format!("progress_bar shape #{idx} 'max' must be > 0"));
            }
        }
        out.push(Value::Object(normalized));
    }
    Ok(out)
}

fn parse_astrotoo_items(raw: Option<&Value>) -> Result<Vec<AstroTooClockItem>, String> {
    let Some(v) = raw else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v
        .as_array()
        .ok_or_else(|| "Field 'astrotoo_items' must be an array".to_string())?;
    let mut items = Vec::with_capacity(arr.len());
    for (idx, val) in arr.iter().enumerate() {
        let mut item: AstroTooClockItem = serde_json::from_value(val.clone())
            .map_err(|e| format!("Invalid astrotoo_items[{idx}]: {e}"))?;
        if item.item_id.trim().is_empty() {
            item.item_id = format!("DispItem_{}", idx + 1);
        }
        item.color_1 = normalize_hex_color_flexible(&item.color_1)
            .map_err(|e| format!("astrotoo_items[{idx}].color_1: {e}"))?;
        item.color_2 = normalize_hex_color_flexible(&item.color_2)
            .map_err(|e| format!("astrotoo_items[{idx}].color_2: {e}"))?;
        if !matches!(item.alig, 3 | 4 | 5) {
            item.alig = 3;
        }
        item.transp = item.transp.min(100);
        items.push(item);
    }
    Ok(items)
}

async fn deliver_astrotoo_watchface(
    ip: &str,
    device_id: Option<u64>,
    bg_png_data_url: &str,
    items: Vec<AstroTooClockItem>,
    watchface_name: Option<&str>,
    explicit_clock_id: Option<u64>,
    bg_color: Option<String>,
) -> Result<(u64, bool), String> {
    let name = watchface_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("PixelHub MCP")
        .to_string();

    let existing_id = explicit_clock_id.filter(|&id| id > 0).or_else(|| {
        ASTROTOO_MCP_CLOCKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(ip)
            .copied()
    });

    let (clock_id, patched) = if let Some(cid) = existing_id {
        match crate::astrotoo_commands::astrotoo_patch_watchface(
            ip.to_string(),
            device_id,
            cid,
            Some(name.clone()),
            Some(bg_png_data_url.to_string()),
            items.clone(),
            bg_color.clone(),
            None,
        )
        .await
        {
            Ok(()) => (cid, true),
            Err(_) => {
                let new_id = crate::astrotoo_commands::astrotoo_create_watchface(
                    ip.to_string(),
                    device_id,
                    name,
                    bg_png_data_url.to_string(),
                    items,
                    bg_color,
                    None,
                )
                .await?;
                (new_id, false)
            }
        }
    } else {
        let new_id = crate::astrotoo_commands::astrotoo_create_watchface(
            ip.to_string(),
            device_id,
            name,
            bg_png_data_url.to_string(),
            items,
            bg_color,
            None,
        )
        .await?;
        (new_id, false)
    };

    ASTROTOO_MCP_CLOCKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ip.to_string(), clock_id);

    if let Ok(bytes) = decode_base64_raw_bytes(bg_png_data_url) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            if let Ok(jpeg) = encode_jpeg_preview_bytes(&img, MAX_PREVIEW_SIDE) {
                crate::screen_state::set_image(ip, 0, jpeg);
            }
        }
    }

    Ok((clock_id, patched))
}

fn try_store_image_bytes(bytes: &[u8]) -> Option<String> {
    let app = local_api::app_handle()?;
    crate::image_store::store_bytes_with_app(app, bytes).ok()
}

// ---------------------------------------------------------------------------
// Tool execution
// ---------------------------------------------------------------------------

async fn execute_tool<D: DeviceProvider, R: RpcExecutor>(
    name: &str,
    args: &Value,
    devices: &D,
    rpc: &R,
) -> Value {
    let list = devices.devices();
    let result = match name {
        "list_devices" => tool_list_devices(args, &list).await.map(|v| (v, Vec::new())),
        "get_device_screens" => tool_get_device_screens(args, &list).await,
        "get_system_metrics" => tool_get_system_metrics().await.map(|v| (v, Vec::new())),
        "set_brightness" => tool_set_brightness(args, &list).await.map(|v| (v, Vec::new())),
        "set_screen_power" => tool_set_screen_power(args, &list).await.map(|v| (v, Vec::new())),
        "set_ambient_light" => tool_set_ambient_light(args, &list).await.map(|v| (v, Vec::new())),
        "send_screen_text" => tool_send_screen_text(args, &list, rpc).await,
        "send_screen_image" => tool_send_screen_image(args, &list, rpc).await,
        "select_dial" => tool_select_dial(args, &list, devices.cloud_base_url())
            .await
            .map(|v| (v, Vec::new())),
        "set_pc_monitor" => tool_set_pc_monitor(args, &list, rpc)
            .await
            .map(|v| (v, Vec::new())),
        other => Err(format!(
            "Unknown tool '{}'. Call tools/list to see available tools.",
            other
        )),
    };

    match result {
        Ok((val, images)) => tool_ok_with_images(val, images),
        Err(err) => tool_err(err),
    }
}

async fn tool_list_devices(args: &Value, devices: &[ApiDeviceInfo]) -> Result<Value, String> {
    let probe = args.get("probe").and_then(Value::as_bool).unwrap_or(true);
    let pc_statuses = crate::pc_monitor::get_pc_monitor_status();

    let mut out = Vec::with_capacity(devices.len());
    for d in devices {
        let profile = device_profile(&d.device_type);
        let pc_running = pc_statuses
            .get(&d.ip_address)
            .map(|s| s.running)
            .unwrap_or(false);
        let status = if probe {
            let dtype = (!d.device_type.is_empty()).then(|| d.device_type.clone());
            let st = crate::device_commands::check_device(d.ip_address.clone(), dtype).await;
            serde_json::to_value(st).unwrap_or(Value::String("unknown".into()))
        } else {
            Value::String("unknown".into())
        };
        out.push(json!({
            "ip_address": d.ip_address,
            "name": d.name,
            "device_type": d.device_type,
            "device_id": d.device_id,
            "status": status,
            "pc_monitor_running": pc_running,
            "screen_count": profile.screen_count,
            "canvas_size": profile.canvas_size,
            "supports_live_text": profile.supports_live_text,
            "supports_ambient_light": profile.supports_ambient_light,
            "supports_pc_monitor": profile.supports_pc_monitor,
            "supports_watchface_items": profile.supports_watchface_items,
            "supports_save_screen": true,
        }));
    }

    Ok(json!({
        "devices": out,
        "note": "Live screen values (Times Gate) and PC Monitor are served by PixelHub and stop updating when PixelHub is closed."
    }))
}

async fn tool_get_device_screens(
    args: &Value,
    devices: &[ApiDeviceInfo],
) -> Result<(Value, Vec<ToolImage>), String> {
    let include_cloud = args
        .get("include_cloud_dials")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let include_preview = args
        .get("include_preview")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), true)?;
    let profile = device_profile(&device.device_type);
    let filter_index = parse_screen_index_for_profile(args, profile, false)?;
    let mut images = Vec::new();

    match profile.family {
        DeviceFamily::AstroToo => {
            let clock_info = crate::astrotoo_commands::astrotoo_get_clock_info(
                device.ip_address.clone(),
                device.device_id,
                None,
            )
            .await;
            let mut body = match clock_info {
                Ok(info) => json!({
                    "device": device.ip_address,
                    "device_type": device.device_type,
                    "canvas_size": profile.canvas_size,
                    "active_clock": {
                        "clock_id": info.clock_id,
                        "name": info.clock_name,
                        "item_count": info.items.len(),
                    }
                }),
                Err(err) => json!({
                    "device": device.ip_address,
                    "device_type": device.device_type,
                    "canvas_size": profile.canvas_size,
                    "active_clock": null,
                    "error": err,
                }),
            };
            if include_preview {
                let snap = crate::astrotoo_commands::astrotoo_get_screen_snapshot(
                    device.ip_address.clone(),
                    device.device_id,
                )
                .await;
                if let Ok(data_url) = snap {
                    if let Some(b64) = data_url_to_preview_png_b64(&data_url, MAX_PREVIEW_SIDE) {
                        body["preview_included"] = json!(true);
                        images.push(ToolImage {
                            base64: b64,
                            mime_type: "image/png",
                        });
                    }
                } else {
                    let app_screens =
                        crate::screen_state::get_device_screens(device.ip_address.clone()).await;
                    if let Some(img_url) = app_screens
                        .first()
                        .and_then(|s| s.as_ref())
                        .and_then(|s| s.image.as_deref())
                    {
                        if let Some(b64) = data_url_to_preview_png_b64(img_url, MAX_PREVIEW_SIDE) {
                            body["preview_included"] = json!(true);
                            body["preview_source"] = json!("app_sent");
                            images.push(ToolImage {
                                base64: b64,
                                mime_type: "image/png",
                            });
                        }
                    }
                }
            }
            Ok((body, images))
        }
        DeviceFamily::Pixoo => {
            let active = crate::clock_store::get_active_clock_id(device.ip_address.clone()).await;
            let app_screens =
                crate::screen_state::get_device_screens(device.ip_address.clone()).await;
            let first = app_screens.first().and_then(|s| s.as_ref());
            let app_sent = first.map(|s| {
                json!({
                    "kind": s.kind,
                    "has_image": s.image.is_some(),
                    "clock_id": s.clock_id,
                    "sent_ago_ms": s.sent_ago_ms,
                })
            });
            if include_preview {
                if let Some(img_url) = first.and_then(|s| s.image.as_deref()) {
                    if let Some(b64) = data_url_to_preview_png_b64(img_url, MAX_PREVIEW_SIDE) {
                        images.push(ToolImage {
                            base64: b64,
                            mime_type: "image/png",
                        });
                    }
                }
            }
            let mut body = json!({
                "device": device.ip_address,
                "device_type": device.device_type,
                "canvas_size": profile.canvas_size,
                "app_sent": app_sent,
                "preview_included": !images.is_empty(),
            });
            match active {
                Ok(clock_id) => body["active_clock_id"] = json!(clock_id),
                Err(err) => {
                    body["active_clock_id"] = Value::Null;
                    body["error"] = Value::String(err);
                }
            }
            Ok((body, images))
        }
        DeviceFamily::TimesGate => {
            let app_screens =
                crate::screen_state::get_device_screens(device.ip_address.clone()).await;
            let live_idle = live_screen::get_live_screen_idle(device.ip_address.clone());
            let (cloud_summary, cloud_error) = if include_cloud {
                match crate::dial_preview::get_dial_summary(&device.ip_address).await {
                    Ok(summary) => (Some(summary), None),
                    Err(err) => (None, Some(err)),
                }
            } else {
                (None, None)
            };

            let indices: Vec<usize> = match filter_index {
                Some(i) => vec![i as usize],
                None => (0..5).collect(),
            };
            let mut screens = Vec::with_capacity(indices.len());
            for idx in indices {
                let raw_screen = app_screens.get(idx).and_then(|s| s.as_ref());
                let app_sent = raw_screen.map(|s| {
                    let texts: Vec<Value> = s
                        .texts
                        .iter()
                        .map(|t| {
                            json!({
                                "text": t.text,
                                "x": t.x,
                                "y": t.y,
                                "width": t.width,
                                "font": t.font,
                                "color": t.color,
                            })
                        })
                        .collect();
                    json!({
                        "kind": s.kind,
                        "has_image": s.image.is_some(),
                        "clock_id": s.clock_id,
                        "pc_monitor_values": s.values,
                        "live_texts": texts,
                        "sent_ago_ms": s.sent_ago_ms,
                    })
                });
                let cloud_dial = cloud_summary
                    .as_ref()
                    .and_then(|s| s.screens.get(idx))
                    .map(|d| {
                        json!({
                            "clock_id": d.clock_id,
                            "select_index": d.select_index,
                            "name": d.name,
                        })
                    });

                let mut has_preview = false;
                if include_preview {
                    if let Some(img_url) = raw_screen.and_then(|s| s.image.as_deref()) {
                        if let Some(b64) = data_url_to_preview_png_b64(img_url, MAX_PREVIEW_SIDE) {
                            has_preview = true;
                            images.push(ToolImage {
                                base64: b64,
                                mime_type: "image/png",
                            });
                        }
                    }
                }

                screens.push(json!({
                    "screen_index": idx,
                    "app_sent": app_sent,
                    "live_idle_seconds": live_idle.get(idx).copied().flatten(),
                    "cloud_dial": cloud_dial,
                    "preview_included": has_preview,
                }));
            }

            let whole_dial = cloud_summary.and_then(|s| s.whole).map(|w| {
                json!({
                    "clock_id": w.clock_id,
                    "name": w.name,
                    "selected_at": w.selected_at,
                })
            });

            let mut body = json!({
                "device": device.ip_address,
                "device_type": if device.device_type.is_empty() { "Times Gate" } else { &device.device_type },
                "canvas_size": profile.canvas_size,
                "screens": screens,
                "whole_dial": whole_dial,
            });
            if let Some(err) = cloud_error {
                body["cloud_error"] = Value::String(err);
            }
            Ok((body, images))
        }
    }
}

async fn tool_get_system_metrics() -> Result<Value, String> {
    let m = crate::system_metrics::get_system_metrics().await?;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let ram_percent = if m.memory_total > 0 {
        Some(round1(m.memory_used as f64 / m.memory_total as f64 * 100.0))
    } else {
        None
    };
    let disks: Vec<Value> = m
        .disks
        .iter()
        .map(|d| {
            json!({
                "name": d.name,
                "mount_point": d.mount_point,
                "usage_percent": round1_f32(d.usage_percent),
                "used_gb": round1(d.used_space as f64 / GIB),
                "total_gb": round1(d.total_space as f64 / GIB),
            })
        })
        .collect();
    let mut placeholders: Vec<String> = METRIC_PLACEHOLDER_KEYS
        .iter()
        .map(|k| format!("{{{}}}", k))
        .collect();
    for k in ["{time}", "{time_us}", "{date}", "{date_us}", "{uptime}"] {
        placeholders.push(k.to_string());
    }

    Ok(json!({
        "cpu": {
            "usage_percent": round1_f32(m.cpu_usage),
            "temperature_c": m.cpu_temperature.map(round1_f32),
            "temperature_issue": m.cpu_temperature_issue,
            "power_w": m.cpu_power.map(round1_f32),
            "clock_mhz": m.cpu_clock.map(round1_f32),
        },
        "gpu": {
            "usage_percent": m.gpu_usage.map(round1_f32),
            "temperature_c": m.gpu_temperature.map(round1_f32),
            "power_w": m.gpu_power.map(round1_f32),
            "clock_mhz": m.gpu_clock.map(round1_f32),
            "vram_used_mb": m.vram_used.map(round1_f32),
            "vram_total_mb": m.vram_total.map(round1_f32),
        },
        "memory": {
            "usage_percent": ram_percent,
            "used_gb": round1(m.memory_used as f64 / GIB),
            "total_gb": round1(m.memory_total as f64 / GIB),
        },
        "disks": disks,
        "fans_rpm": {
            "cpu": m.fan_cpu.map(round1_f32),
            "gpu": m.fan_gpu.map(round1_f32),
            "case": m.fan_case.map(round1_f32),
            "pump": m.fan_pump.map(round1_f32),
        },
        "network_mbps": {
            "down": m.net_down.map(|b| round1(b * 8.0 / 1_000_000.0)),
            "up": m.net_up.map(|b| round1(b * 8.0 / 1_000_000.0)),
        },
        "live_placeholders": placeholders,
    }))
}

async fn tool_set_brightness(args: &Value, devices: &[ApiDeviceInfo]) -> Result<Value, String> {
    let raw = args
        .get("brightness")
        .and_then(Value::as_i64)
        .ok_or_else(|| "Missing required integer 'brightness' (0..100)".to_string())?;
    if !(0..=100).contains(&raw) {
        return Err(format!("Brightness must be between 0 and 100, got {}", raw));
    }
    let brightness = raw as u8;
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), false)?;
    let profile = device_profile(&device.device_type);

    if profile.family == DeviceFamily::AstroToo {
        crate::astrotoo_commands::set_astrotoo_brightness(
            &device.ip_address,
            device.device_id,
            brightness,
        )
        .await?;
    } else {
        crate::device_commands::set_brightness(device.ip_address.clone(), brightness.into()).await?;
    }

    Ok(json!({
        "ok": true,
        "device": device.ip_address,
        "brightness": brightness,
    }))
}

async fn tool_set_screen_power(args: &Value, devices: &[ApiDeviceInfo]) -> Result<Value, String> {
    let on = args
        .get("on")
        .and_then(Value::as_bool)
        .ok_or_else(|| "Missing required boolean 'on'".to_string())?;
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), false)?;
    let profile = device_profile(&device.device_type);

    if profile.family == DeviceFamily::AstroToo {
        crate::astrotoo_commands::set_astrotoo_screen_on(&device.ip_address, device.device_id, on)
            .await?;
    } else {
        crate::device_commands::set_switch_screen(device.ip_address.clone(), u8::from(on).into())
            .await?;
    }

    Ok(json!({
        "ok": true,
        "device": device.ip_address,
        "on": on,
    }))
}

async fn tool_set_ambient_light(args: &Value, devices: &[ApiDeviceInfo]) -> Result<Value, String> {
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), true)?;
    let profile = device_profile(&device.device_type);
    if !profile.supports_ambient_light {
        return Err(format!(
            "Ambient light is only supported on Times Gate, not {}",
            device.device_type
        ));
    }

    let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
    let brightness = match args.get("brightness") {
        None => 100u8,
        Some(v) => {
            let n = v
                .as_i64()
                .ok_or_else(|| "Field 'brightness' must be an integer 0..100".to_string())?;
            if !(0..=100).contains(&n) {
                return Err(format!("Ambient light brightness must be 0..100, got {}", n));
            }
            n as u8
        }
    };
    let effect = parse_ambient_effect(args.get("effect"))?;
    let color = match args.get("color").and_then(Value::as_str) {
        Some(c) => normalize_hex_color_flexible(c)?,
        None => "#ffffff".to_string(),
    };

    crate::device_commands::set_ambient_light(
        device.ip_address.clone(),
        AmbientLight {
            on,
            brightness,
            effect,
            color: color.clone(),
        },
    )
    .await?;

    local_api::emit_event(
        MCP_AMBIENT_LIGHT_EVENT,
        McpAmbientLightEvent {
            ip_address: device.ip_address.clone(),
            light: AmbientLightPayload {
                on,
                brightness,
                effect,
                color: color.clone(),
            },
        },
    );

    Ok(json!({
        "ok": true,
        "device": device.ip_address,
        "on": on,
        "brightness": brightness,
        "effect": effect,
        "effect_name": AMBIENT_EFFECT_NAMES.get(effect as usize).copied().unwrap_or("unknown"),
        "color": color,
    }))
}

#[derive(Debug, Clone)]
struct RawTextSpec {
    text: String,
    color: Option<String>,
    x: Option<i64>,
    y: Option<i64>,
    width: Option<i64>,
    font: Option<Value>,
    font_size: Option<i64>,
    align: Option<Value>,
    valign: Option<String>,
    bold: Option<bool>,
}

fn parse_text_spec(obj: &Map<String, Value>) -> Result<RawTextSpec, String> {
    let text = obj
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "Each text entry must have a string 'text' field".to_string())?;
    if text.trim().is_empty() {
        return Err("Text must not be empty".to_string());
    }

    let get_opt_i64 = |key: &str| -> Result<Option<i64>, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_i64()
                .map(Some)
                .ok_or_else(|| format!("Field '{}' must be an integer", key)),
        }
    };

    let color = match obj.get("color") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| "Field 'color' must be a hex color string like #ffffff".to_string())?;
            Some(normalize_hex_color_flexible(s)?)
        }
    };

    let valign = match obj.get("valign") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| "Field 'valign' must be 'top', 'middle', or 'bottom'".to_string())?;
            let low = s.trim().to_ascii_lowercase();
            if !matches!(low.as_str(), "top" | "middle" | "bottom") {
                return Err(format!(
                    "Invalid valign '{}'; expected 'top', 'middle', or 'bottom'",
                    s
                ));
            }
            Some(low)
        }
    };

    let bold = match obj.get("bold") {
        None | Some(Value::Null) => None,
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| "Field 'bold' must be a boolean".to_string())?,
    };

    Ok(RawTextSpec {
        text: text.to_string(),
        color,
        x: get_opt_i64("x")?,
        y: get_opt_i64("y")?,
        width: get_opt_i64("width")?,
        font: obj.get("font").cloned().filter(|v| !v.is_null()),
        font_size: get_opt_i64("font_size")?,
        align: obj.get("align").cloned().filter(|v| !v.is_null()),
        valign,
        bold,
    })
}

async fn resolve_background_arg(args: &Value) -> Result<(String, bool, Option<String>), String> {
    let bg_path = args
        .get("background_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw = if let Some(p) = bg_path {
        p
    } else {
        args.get("background")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("#000000")
    };

    if raw.starts_with('#') {
        let hex = normalize_hex_color_flexible(raw)?;
        return Ok((hex.clone(), true, Some(hex)));
    }
    if raw.eq_ignore_ascii_case("current") {
        return Ok(("current".to_string(), false, None));
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Ok((raw.to_string(), false, None));
    }
    if raw.starts_with("data:image/") {
        return Ok((raw.to_string(), false, None));
    }
    // Treat anything else as a local image file path.
    let bytes = read_local_image_bytes(raw).await?;
    let mime = sniff_image_mime(&bytes);
    let data_url = format!(
        "data:{};base64,{}",
        mime,
        general_purpose::STANDARD.encode(&bytes)
    );
    Ok((data_url, false, None))
}

async fn save_screen_via_rpc<R: RpcExecutor>(
    rpc: &R,
    ip: &str,
    profile: DeviceProfile,
    screen_index: u32,
    image_bytes: Option<&[u8]>,
    image_data_url: Option<&str>,
    live_texts: &[LiveText],
    astrotoo_items: &[AstroTooClockItem],
    astrotoo_clock_id: Option<u64>,
    watchface_name: Option<&str>,
    bg_color: &str,
) -> Result<bool, String> {
    if profile.family == DeviceFamily::AstroToo {
        let stored_name = image_bytes.and_then(try_store_image_bytes);
        let res = rpc
            .call(
                "mcp_save_astrotoo_watchface".to_string(),
                json!({
                    "device_ip": ip,
                    "clock_id": astrotoo_clock_id.unwrap_or(0),
                    "name": watchface_name.unwrap_or("PixelHub MCP"),
                    "background_color": bg_color,
                    "background_stored": stored_name,
                    "background_data": if stored_name.is_none() { image_data_url } else { None },
                    "items": astrotoo_items,
                }),
            )
            .await;
        return Ok(res.is_ok());
    }

    let stored_name = image_bytes.and_then(try_store_image_bytes);
    let live_payload: Vec<Value> = live_texts
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "content": t.template,
                "x": t.x,
                "y": t.y,
                "deviceFont": t.font,
                "color": t.color,
                "alignment": 1,
            })
        })
        .collect();
    let res = rpc
        .call(
            "mcp_save_screen_config".to_string(),
            json!({
                "device_ip": ip,
                "screen_index": screen_index,
                "image_stored": stored_name,
                "image_data": if stored_name.is_none() { image_data_url } else { None },
                "texts": live_payload,
            }),
        )
        .await;
    Ok(res.is_ok())
}

async fn tool_send_screen_text<R: RpcExecutor>(
    args: &Value,
    devices: &[ApiDeviceInfo],
    rpc: &R,
) -> Result<(Value, Vec<ToolImage>), String> {
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), true)?;
    let profile = device_profile(&device.device_type);
    let screen_index = parse_screen_index_for_profile(args, profile, true)?.unwrap();
    let canvas_size = profile.canvas_size;
    let max_coord = (canvas_size - 1) as i64;

    let save = args.get("save").and_then(Value::as_bool).unwrap_or(false);
    let include_preview = args
        .get("include_preview")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let watchface_name = args.get("watchface_name").and_then(Value::as_str);
    let explicit_clock_id = args.get("clock_id").and_then(Value::as_u64).filter(|&id| id > 0);

    let (background_normalized, is_solid_hex, solid_hex_opt) =
        resolve_background_arg(args).await?;
    let shapes = validate_shapes(args.get("shapes"))?;
    let astrotoo_items = parse_astrotoo_items(args.get("astrotoo_items"))?;
    if !astrotoo_items.is_empty() && !profile.supports_watchface_items {
        return Err(format!(
            "astrotoo_items are only supported on AstroToo, not {}",
            device.device_type
        ));
    }

    let scrim = match args.get("scrim") {
        None | Some(Value::Null) => None,
        Some(v @ Value::Bool(_)) => Some(v.clone()),
        Some(v) => {
            let num = v
                .as_f64()
                .ok_or_else(|| "Field 'scrim' must be a boolean or number 0..1".to_string())?;
            if !(0.0..=1.0).contains(&num) {
                return Err(format!("Field 'scrim' must be between 0 and 1, got {}", num));
            }
            Some(json!(num))
        }
    };

    let specs: Vec<RawTextSpec> = if let Some(arr) = args.get("texts") {
        let items = arr
            .as_array()
            .ok_or_else(|| "Field 'texts' must be an array".to_string())?;
        if items.len() > MAX_LIVE_TEXTS {
            return Err(format!(
                "Too many text items ({}); maximum is {}",
                items.len(),
                MAX_LIVE_TEXTS
            ));
        }
        let mut parsed = Vec::with_capacity(items.len());
        for item in items {
            let obj = item
                .as_object()
                .ok_or_else(|| "Each item in 'texts' must be an object".to_string())?;
            parsed.push(parse_text_spec(obj)?);
        }
        parsed
    } else if args.get("text").is_some() {
        let obj = args
            .as_object()
            .ok_or_else(|| "Invalid arguments object".to_string())?;
        vec![parse_text_spec(obj)?]
    } else {
        Vec::new()
    };

    if specs.is_empty() && shapes.is_empty() && astrotoo_items.is_empty() {
        return Err("Provide at least one of 'text', 'texts', 'shapes', or 'astrotoo_items'".to_string());
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut live_texts: Vec<LiveText> = Vec::new();
    let mut static_texts: Vec<Value> = Vec::new();
    let mut live_values: Map<String, Value> = Map::new();
    let mut metrics_cache: Option<Option<crate::system_metrics::SystemMetrics>> = None;

    for spec in specs {
        let has_placeholder = has_live_placeholder(&spec.text);
        let color = spec.color.unwrap_or_else(|| "#ffffff".to_string());
        let align = parse_align(spec.align.as_ref())?;

        if has_placeholder && profile.supports_live_text {
            let live_idx = live_texts.len();
            if live_idx >= MAX_LIVE_TEXTS {
                return Err(format!("Maximum {} live texts per screen", MAX_LIVE_TEXTS));
            }
            let font_id = match spec.font {
                None => 4u32,
                Some(ref fv) => {
                    let id = fv.as_u64().ok_or_else(|| {
                        format!(
                            "Live text font must be a verified numeric device font ID from {:?}",
                            KNOWN_DEVICE_FONTS
                        )
                    })? as u32;
                    if !KNOWN_DEVICE_FONTS.contains(&id) {
                        return Err(format!(
                            "Unsupported device font {} for live text (would hang the screen on 'loading...'). Use one of {:?}.",
                            id, KNOWN_DEVICE_FONTS
                        ));
                    }
                    id
                }
            };
            let x = match spec.x {
                None => 4u32,
                Some(v) if (0..=max_coord).contains(&v) => v as u32,
                Some(v) => return Err(format!("Live text x must be 0..{max_coord}, got {v}")),
            };
            let default_y = 4i64 + (live_idx as i64) * 20;
            let y = match spec.y {
                None => {
                    if default_y > max_coord {
                        return Err(format!(
                            "Default y position {default_y} exceeds screen height ({max_coord}); specify explicit y"
                        ));
                    }
                    default_y as u32
                }
                Some(v) if (0..=max_coord).contains(&v) => v as u32,
                Some(v) => return Err(format!("Live text y must be 0..{max_coord}, got {v}")),
            };
            let width = match spec.width {
                None => canvas_size - x,
                Some(w) if w >= 1 && (w as u32) <= canvas_size => {
                    if x + w as u32 > canvas_size {
                        return Err(format!(
                            "Live text x ({x}) + width ({w}) exceeds screen width ({canvas_size})"
                        ));
                    }
                    w as u32
                }
                Some(w) => return Err(format!("Live text width must be 1..{canvas_size}, got {w}")),
            };
            if let Some(a) = align {
                if a != "left" {
                    warnings.push(format!(
                        "Live text '{}' requested align='{}', but Times Gate ignores align for live items and renders left-aligned.",
                        spec.text, a
                    ));
                }
            }
            if font_id == 20 {
                let literal = literal_text_outside_placeholders(&spec.text);
                if literal
                    .chars()
                    .any(|c| !c.is_ascii_digit() && c != '%' && !c.is_whitespace())
                {
                    warnings.push(format!(
                        "Font 20 draws digits and '%' only; literal characters in '{}' may be skipped on the device.",
                        spec.text
                    ));
                }
            }

            live_texts.push(LiveText {
                id: (live_idx as u32) + 1,
                template: spec.text,
                x,
                y,
                width,
                font: font_id,
                color: color.to_ascii_uppercase(),
                align: 1,
            });
        } else {
            let rendered_text = if has_placeholder {
                if metrics_cache.is_none() {
                    metrics_cache = Some(crate::system_metrics::get_system_metrics().await.ok());
                }
                let metrics = metrics_cache.as_ref().and_then(|m| m.as_ref());
                let hint = if profile.supports_watchface_items {
                    " Use astrotoo_items for native updating AstroToo widgets."
                } else {
                    ""
                };
                warnings.push(format!(
                    "Device '{}' does not support auto-updating live text placeholders; '{}' was rendered as a snapshot at send time.{hint}",
                    device.device_type, spec.text
                ));
                live_screen::render_template(&spec.text, metrics)
            } else {
                spec.text
            };

            if let Some(x) = spec.x {
                if !(0..=max_coord).contains(&x) {
                    return Err(format!("Static text x must be 0..{max_coord}, got {x}"));
                }
            }
            if let Some(y) = spec.y {
                if !(0..=max_coord).contains(&y) {
                    return Err(format!("Static text y must be 0..{max_coord}, got {y}"));
                }
            }
            let max_font_size = canvas_size.min(280) as i64;
            if let Some(fs) = spec.font_size {
                if !(4..=max_font_size).contains(&fs) {
                    return Err(format!("Static text font_size must be 4..{max_font_size}, got {fs}"));
                }
            }
            static_texts.push(json!({
                "text": rendered_text,
                "color": color,
                "x": spec.x,
                "y": spec.y,
                "font": spec.font,
                "font_size": spec.font_size,
                "align": align,
                "valign": spec.valign,
                "bold": spec.bold,
            }));
        }
    }

    if !live_texts.is_empty() && include_preview {
        let metrics = crate::system_metrics::get_system_metrics().await.ok();
        for lt in &live_texts {
            for key in extract_placeholder_keys(&lt.template) {
                let val = live_screen::render_template(&format!("{{{key}}}"), metrics.as_ref());
                live_values.insert(key, Value::String(val));
            }
        }
    }

    let mode = match (!static_texts.is_empty() || !shapes.is_empty(), !live_texts.is_empty()) {
        (true, true) => "mixed",
        (false, true) => "live",
        (true, false) => "static",
        (false, false) => {
            if !astrotoo_items.is_empty() {
                "watchface"
            } else {
                return Err("No elements to display".to_string());
            }
        }
    };

    let mut preview_images = Vec::new();
    let mut astrotoo_clock_id: Option<u64> = None;
    let mut saved = false;
    let mut animated = false;

    if profile.family == DeviceFamily::TimesGate && mode == "live" && is_solid_hex && !save {
        let png_bytes = encode_solid_png_bytes(&background_normalized, canvas_size)?;
        let bg_png = format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(&png_bytes)
        );
        live_screen::send_live_screen(
            device.ip_address.clone(),
            screen_index,
            bg_png,
            live_texts.clone(),
            None,
        )
        .await?;
        if include_preview {
            preview_images.push(ToolImage {
                base64: general_purpose::STANDARD.encode(&png_bytes),
                mime_type: "image/png",
            });
        }
    } else {
        let live_payload: Vec<Value> = live_texts
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "template": t.template,
                    "x": t.x,
                    "y": t.y,
                    "width": t.width,
                    "font": t.font,
                    "color": t.color,
                    "align": t.align,
                })
            })
            .collect();
        let mut rpc_payload = json!({
            "device_ip": device.ip_address,
            "screen_index": screen_index,
            "canvas_size": canvas_size,
            "background": background_normalized,
            "shapes": shapes,
            "static_texts": static_texts,
            "live_texts": live_payload,
            "live_rendered_values": Value::Object(live_values),
            "astrotoo_items": astrotoo_items,
            "include_preview": include_preview,
        });
        if let Some(s) = scrim {
            rpc_payload["scrim"] = s;
        }
        let rendered = rpc.call("mcp_render_screen".to_string(), rpc_payload).await?;

        let png_data_url = rendered.get("png_data_url").and_then(Value::as_str);
        let animated_gif_url = rendered.get("animated_gif_data_url").and_then(Value::as_str);
        let overlay_url = rendered.get("overlay_png_data_url").and_then(Value::as_str);
        let preview_url = rendered
            .get("preview_png_data_url")
            .and_then(Value::as_str)
            .or(png_data_url);

        if include_preview {
            if let Some(pu) = preview_url {
                if let Some(b64) = data_url_to_preview_png_b64(pu, MAX_PREVIEW_SIDE) {
                    preview_images.push(ToolImage {
                        base64: b64,
                        mime_type: "image/png",
                    });
                }
            }
        }

        let save_bytes: Option<Vec<u8>>;
        let save_data_url: Option<String>;

        match profile.family {
            DeviceFamily::TimesGate => {
                if let Some(gif_url) = animated_gif_url {
                    animated = true;
                    save_bytes = decode_base64_raw_bytes(gif_url).ok();
                    save_data_url = Some(gif_url.to_string());
                    if !live_texts.is_empty() {
                        live_screen::send_live_screen(
                            device.ip_address.clone(),
                            screen_index,
                            gif_url.to_string(),
                            live_texts.clone(),
                            overlay_url.map(String::from),
                        )
                        .await?;
                    } else {
                        crate::draw_commands::upload_animated_image(
                            device.ip_address.clone(),
                            screen_index,
                            gif_url.to_string(),
                            overlay_url.map(String::from),
                        )
                        .await?;
                    }
                } else if let Some(pu) = png_data_url {
                    save_bytes = decode_base64_raw_bytes(pu).ok();
                    save_data_url = Some(pu.to_string());
                    if !live_texts.is_empty() {
                        live_screen::send_live_screen(
                            device.ip_address.clone(),
                            screen_index,
                            pu.to_string(),
                            live_texts.clone(),
                            None,
                        )
                        .await?;
                    } else {
                        crate::draw_commands::upload_image_data(
                            device.ip_address.clone(),
                            screen_index,
                            pu.to_string(),
                        )
                        .await?;
                    }
                } else {
                    return Err("WebView renderer did not return png_data_url or animated_gif_data_url".to_string());
                }
            }
            DeviceFamily::Pixoo => {
                if let Some(gif_url) = animated_gif_url {
                    let bytes = decode_base64_raw_bytes(gif_url)?;
                    save_bytes = Some(bytes.clone());
                    save_data_url = Some(gif_url.to_string());
                    let res = send_pixoo_image_bytes(
                        &device.ip_address,
                        canvas_size,
                        bytes,
                        ImageFit::Stretch,
                        overlay_url,
                    )
                    .await?;
                    animated = res.is_some();
                } else if let Some(pu) = png_data_url {
                    let bytes = decode_base64_raw_bytes(pu)?;
                    save_bytes = Some(bytes.clone());
                    save_data_url = Some(pu.to_string());
                    send_pixoo_image_bytes(
                        &device.ip_address,
                        canvas_size,
                        bytes,
                        ImageFit::Stretch,
                        None,
                    )
                    .await?;
                } else {
                    return Err("WebView renderer did not return image bytes for Pixoo".to_string());
                }
            }
            DeviceFamily::AstroToo => {
                let bg_url = png_data_url
                    .ok_or_else(|| "WebView renderer did not return png_data_url for AstroToo".to_string())?;
                save_bytes = decode_base64_raw_bytes(bg_url).ok();
                save_data_url = Some(bg_url.to_string());
                let (cid, _) = deliver_astrotoo_watchface(
                    &device.ip_address,
                    device.device_id,
                    bg_url,
                    astrotoo_items.clone(),
                    watchface_name,
                    explicit_clock_id,
                    solid_hex_opt.clone(),
                )
                .await?;
                astrotoo_clock_id = Some(cid);
            }
        }

        if save {
            saved = save_screen_via_rpc(
                rpc,
                &device.ip_address,
                profile,
                screen_index,
                save_bytes.as_deref(),
                save_data_url.as_deref(),
                &live_texts,
                &astrotoo_items,
                astrotoo_clock_id,
                watchface_name,
                solid_hex_opt.as_deref().unwrap_or("#0f1219"),
            )
            .await?;
        }
    }

    let mut out = json!({
        "ok": true,
        "device": device.ip_address,
        "device_type": device.device_type,
        "canvas_size": canvas_size,
        "screen_index": screen_index,
        "mode": mode,
        "animated": animated,
        "saved": saved,
        "temporary": !saved,
        "preview_included": !preview_images.is_empty(),
    });
    if let Some(cid) = astrotoo_clock_id {
        out["clock_id"] = json!(cid);
    }
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    if (mode == "live" || mode == "mixed") && profile.supports_live_text {
        out["note"] = Value::String(
            "Live values are served by PixelHub and stop updating when PixelHub is closed."
                .to_string(),
        );
    }
    Ok((out, preview_images))
}

async fn tool_send_screen_image<R: RpcExecutor>(
    args: &Value,
    devices: &[ApiDeviceInfo],
    rpc: &R,
) -> Result<(Value, Vec<ToolImage>), String> {
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), true)?;
    let profile = device_profile(&device.device_type);
    let screen_index = parse_screen_index_for_profile(args, profile, true)?.unwrap();
    let fit = parse_fit(args.get("fit").and_then(Value::as_str))?;
    let save = args.get("save").and_then(Value::as_bool).unwrap_or(false);
    let include_preview = args
        .get("include_preview")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let watchface_name = args.get("watchface_name").and_then(Value::as_str);
    let explicit_clock_id = args.get("clock_id").and_then(Value::as_u64).filter(|&id| id > 0);

    let url = args.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let path = args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let data = args.get("data").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());

    let provided = usize::from(url.is_some()) + usize::from(path.is_some()) + usize::from(data.is_some());
    if provided != 1 {
        return Err("Provide exactly one of 'url', 'path', or 'data'".to_string());
    }

    let (bytes, source) = if let Some(u) = url {
        (download_image_bytes(u).await?, "url")
    } else if let Some(p) = path {
        (read_local_image_bytes(p).await?, "path")
    } else {
        (decode_base64_raw_bytes(data.unwrap())?, "data")
    };

    let mut preview_images = Vec::new();
    if include_preview {
        let preview_side = profile.canvas_size.min(MAX_PREVIEW_SIDE);
        if let Ok(img) = image::load_from_memory(&bytes) {
            let canvas = fit_image_to_canvas(&img, profile.canvas_size, fit);
            if let Ok(b64) = encode_preview_png_b64(&DynamicImage::ImageRgba8(canvas), preview_side) {
                preview_images.push(ToolImage {
                    base64: b64,
                    mime_type: "image/png",
                });
            }
        }
    }

    let mut animated = false;
    let mut frames_sent: Option<usize> = None;
    let mut truncated: Option<bool> = None;
    let mut astrotoo_clock_id: Option<u64> = None;

    match profile.family {
        DeviceFamily::TimesGate => {
            if let Some(anim) = send_image_bytes(&device.ip_address, screen_index, bytes.clone(), fit).await? {
                animated = true;
                frames_sent = Some(anim.sent_frames);
                truncated = Some(anim.truncated);
            }
        }
        DeviceFamily::Pixoo => {
            if let Some(anim) = send_pixoo_image_bytes(
                &device.ip_address,
                profile.canvas_size,
                bytes.clone(),
                fit,
                None,
            )
            .await?
            {
                animated = true;
                frames_sent = Some(anim.sent_frames);
                truncated = Some(anim.truncated);
            }
        }
        DeviceFamily::AstroToo => {
            let img = image::load_from_memory(&bytes)
                .map_err(|e| format!("Failed to decode image: {}", e))?;
            let canvas = fit_image_to_canvas(&img, profile.canvas_size, fit);
            let mut png_out = Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(canvas)
                .write_to(&mut png_out, ImageOutputFormat::Png)
                .map_err(|e| format!("Failed to encode AstroToo PNG: {}", e))?;
            let bg_data_url = format!(
                "data:image/png;base64,{}",
                general_purpose::STANDARD.encode(png_out.into_inner())
            );
            let (cid, _) = deliver_astrotoo_watchface(
                &device.ip_address,
                device.device_id,
                &bg_data_url,
                Vec::new(),
                watchface_name,
                explicit_clock_id,
                None,
            )
            .await?;
            astrotoo_clock_id = Some(cid);
        }
    }

    let saved = if save {
        let mime = sniff_image_mime(&bytes);
        let data_url = format!("data:{mime};base64,{}", general_purpose::STANDARD.encode(&bytes));
        save_screen_via_rpc(
            rpc,
            &device.ip_address,
            profile,
            screen_index,
            Some(&bytes),
            Some(&data_url),
            &[],
            &[],
            astrotoo_clock_id,
            watchface_name,
            "#0f1219",
        )
        .await?
    } else {
        false
    };

    let mut out = json!({
        "ok": true,
        "device": device.ip_address,
        "device_type": device.device_type,
        "canvas_size": profile.canvas_size,
        "screen_index": screen_index,
        "source": source,
        "animated": animated,
        "saved": saved,
        "temporary": !saved,
        "preview_included": !preview_images.is_empty(),
    });
    if let Some(f) = frames_sent {
        out["frames"] = json!(f);
    }
    if let Some(t) = truncated {
        out["truncated"] = json!(t);
    }
    if let Some(cid) = astrotoo_clock_id {
        out["clock_id"] = json!(cid);
    }
    Ok((out, preview_images))
}

async fn tool_select_dial(
    args: &Value,
    devices: &[ApiDeviceInfo],
    cloud_base_url: &str,
) -> Result<Value, String> {
    let clock_id = args
        .get("clock_id")
        .and_then(Value::as_u64)
        .filter(|&id| id > 0)
        .ok_or_else(|| "Field 'clock_id' must be a positive integer".to_string())?;
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), false)?;
    let profile = device_profile(&device.device_type);
    let screen_index = parse_screen_index_for_profile(args, profile, false)?;

    let lcd_index = if profile.family == DeviceFamily::TimesGate {
        Some(screen_index.unwrap_or(0))
    } else {
        screen_index
    };

    crate::clock_store::select_clock_with_cloud(
        cloud_base_url,
        &device.ip_address,
        device.device_id,
        (!device.device_type.is_empty()).then_some(device.device_type.as_str()),
        clock_id,
        lcd_index,
        None,
    )
    .await?;

    Ok(json!({
        "ok": true,
        "device": device.ip_address,
        "clock_id": clock_id,
        "screen_index": lcd_index,
    }))
}

fn is_webview_unavailable_error(err: &str) -> bool {
    err.contains("App handle is not initialized")
        || err.contains("Webview dropped the request")
        || err.contains("Timed out waiting for webview response")
}

async fn tool_set_pc_monitor<R: RpcExecutor>(
    args: &Value,
    devices: &[ApiDeviceInfo],
    rpc: &R,
) -> Result<Value, String> {
    let enabled = args
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| "Missing required boolean 'enabled'".to_string())?;
    let device = resolve_device(devices, args.get("device").and_then(Value::as_str), true)?;
    let profile = device_profile(&device.device_type);
    if !profile.supports_pc_monitor {
        return Err(format!(
            "PC Monitor is only supported on Times Gate, not {}",
            device.device_type
        ));
    }
    let screen_index = parse_screen_index_for_profile(args, profile, false)?;
    let disk = args
        .get("disk")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let rpc_payload = json!({
        "device_ip": device.ip_address,
        "enabled": enabled,
        "screen_index": screen_index,
        "disk": disk,
    });
    match rpc.call("mcp_pc_monitor".to_string(), rpc_payload).await {
        Ok(_) => {}
        Err(err) if is_webview_unavailable_error(&err) => {
            if enabled {
                let lcd = screen_index.unwrap_or(0);
                let device_type = if device.device_type.is_empty() {
                    Some("Times Gate".to_string())
                } else {
                    Some(device.device_type.clone())
                };
                crate::clock_store::select_clock(
                    device.ip_address.clone(),
                    device.device_id,
                    device_type,
                    PC_MONITOR_CLOCK_ID,
                    Some(lcd),
                    None,
                )
                .await?;
                crate::pc_monitor::start_pc_monitor(device.ip_address.clone(), lcd, disk.clone());
            } else {
                crate::pc_monitor::stop_pc_monitor(device.ip_address.clone());
            }
        }
        Err(err) => return Err(err),
    }

    Ok(json!({
        "ok": true,
        "device": device.ip_address,
        "enabled": enabled,
        "screen_index": screen_index,
        "disk": disk,
        "note": "PC Monitor updates every 2 seconds while PixelHub is running and stops when PixelHub is closed."
    }))
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_mcp_server_status() -> McpServerStatus {
    let (running, error) = {
        let state = SERVER.lock().await;
        (state.running, state.error.clone())
    };
    let config = SHARED.read_config();
    build_status(&config, running, error)
}

#[tauri::command]
pub async fn update_mcp_server_settings(
    settings: McpServerSettingsUpdate,
) -> Result<McpServerStatus, String> {
    if settings.port < MIN_PORT {
        return Err(format!("Port must be between {} and 65535", MIN_PORT));
    }

    let next_config = SHARED.write_config(|cfg| {
        cfg.enabled = settings.enabled;
        cfg.port = settings.port;
        if cfg.token.is_empty() {
            cfg.token = generate_token();
        }
        cfg.clone()
    });
    app_settings::save_mcp_server_settings(next_config.clone());

    let (running, error) = apply_server_state().await;
    Ok(build_status(&next_config, running, error))
}

#[tauri::command]
pub async fn regenerate_mcp_server_token() -> Result<McpServerStatus, String> {
    let next_config = SHARED.write_config(|cfg| {
        cfg.token = generate_token();
        cfg.clone()
    });
    app_settings::save_mcp_server_settings(next_config.clone());

    let (running, error) = {
        let state = SERVER.lock().await;
        (state.running, state.error.clone())
    };
    Ok(build_status(&next_config, running, error))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use tokio::io::AsyncReadExt;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEST_TOKEN: &str = "aabbccdd00112233445566778899eeff";

    fn mock_rpc_render(
        calls: Arc<Mutex<Vec<(String, Value)>>>,
        canvas_size: u32,
    ) -> McpRpc {
        McpRpc::Mock(Arc::new(move |action, payload| {
            calls.lock().unwrap().push((action.clone(), payload.clone()));
            let res = if action == "mcp_render_screen" {
                let sz = payload
                    .get("canvas_size")
                    .and_then(Value::as_u64)
                    .unwrap_or(canvas_size as u64) as u32;
                let data_url = solid_png_data_url("#112233", sz).unwrap();
                Ok(json!({
                    "png_data_url": data_url,
                    "preview_png_data_url": data_url,
                }))
            } else {
                Ok(json!({ "ok": true }))
            };
            Box::pin(async move { res })
        }))
    }

    fn test_devices(
        tg_addr: String,
        astro_addr: String,
        pixoo_addr: String,
        cloud_url: String,
    ) -> McpDevices {
        McpDevices::Fixed(
            Arc::new(vec![
                ApiDeviceInfo {
                    ip_address: tg_addr,
                    name: "Desk Gate".to_string(),
                    device_type: "Times Gate".to_string(),
                    device_id: Some(300012345),
                },
                ApiDeviceInfo {
                    ip_address: astro_addr,
                    name: "Astro Desk".to_string(),
                    device_type: "AstroToo".to_string(),
                    device_id: Some(300396998),
                },
                ApiDeviceInfo {
                    ip_address: pixoo_addr,
                    name: "Pixoo Wall".to_string(),
                    device_type: "Pixoo 64".to_string(),
                    device_id: Some(300067890),
                },
            ]),
            cloud_url,
        )
    }

    async fn mock_cloud() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/Get5LcdInfoV2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ChannelType": 1,
                "LcdIndependence": 978,
                "LcdIndependenceList": [{ "LcdIndependence": 978, "LcdList": [] }]
            })))
            .mount(&server)
            .await;
        server
    }

    async fn ok_device() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 60001,
                "ClockName": "Test Watchface",
                "ItemList": [],
                "snapShotPath": "/snapshot.png"
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/create_local_clock"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ClockId": 77777
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/patch_local_clock"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .mount(&server)
            .await;
        let snap = png_bytes(480, 480, [40, 80, 160]);
        Mock::given(method("GET"))
            .and(path("/snapshot.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(snap))
            .mount(&server)
            .await;
        server
    }

    fn test_shared() -> Arc<SharedState> {
        Arc::new(SharedState::new(McpServerSettings {
            enabled: true,
            port: 0,
            token: TEST_TOKEN.to_string(),
        }))
    }

    async fn spawn_server(
        shared: Arc<SharedState>,
        devices: McpDevices,
        rpc: McpRpc,
    ) -> (SocketAddr, watch::Sender<bool>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let handle = tokio::spawn(serve_loop(listener, rx, shared, devices, rpc));
        (addr, tx, handle)
    }

    async fn send_raw(
        addr: SocketAddr,
        method: &str,
        target: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String, String) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
            method, target, addr, body.len()
        );
        for (k, v) in headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        req.push_str("\r\n");
        req.push_str(body);
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let raw = String::from_utf8_lossy(&buf).into_owned();
        let (head, resp_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head.to_string(), resp_body.to_string())
    }

    fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().skip(1).find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }

    fn png_bytes(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageOutputFormat::Png).unwrap();
        out.into_inner()
    }

    async fn call_tool_full(addr: SocketAddr, tool_name: &str, arguments: Value) -> (bool, Value, Vec<Value>) {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": arguments }
        })
        .to_string();
        let auth = format!("Bearer {}", TEST_TOKEN);
        let (status, _, resp_body) = send_raw(
            addr,
            "POST",
            "/mcp",
            &[("Content-Type", "application/json"), ("Authorization", &auth)],
            &body,
        )
        .await;
        assert_eq!(status, 200, "unexpected HTTP {status}: {resp_body}");
        let val: Value = serde_json::from_str(&resp_body).unwrap();
        let res = &val["result"];
        let is_error = res["isError"].as_bool().unwrap_or(false);
        let images: Vec<Value> = res["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["type"] == "image")
            .cloned()
            .collect();
        let payload = if is_error {
            res["content"][0]["text"].clone()
        } else {
            res["structuredContent"].clone()
        };
        (is_error, payload, images)
    }

    #[test]
    fn device_profiles_cover_all_families_and_future_models() {
        let tg = device_profile("Times Gate");
        assert_eq!((tg.family, tg.screen_count, tg.canvas_size), (DeviceFamily::TimesGate, 5, 128));
        assert!(tg.supports_live_text && tg.supports_ambient_light && tg.supports_pc_monitor);

        let astro = device_profile("AstroToo");
        assert_eq!((astro.family, astro.screen_count, astro.canvas_size), (DeviceFamily::AstroToo, 1, 480));
        assert!(astro.supports_watchface_items && !astro.supports_live_text);

        let p64 = device_profile("Pixoo 64");
        assert_eq!((p64.family, p64.screen_count, p64.canvas_size), (DeviceFamily::Pixoo, 1, 64));

        let p32 = device_profile("Pixoo Max");
        assert_eq!(p32.canvas_size, 32);

        let ditoo = device_profile("Ditoo Pro");
        assert_eq!(ditoo.canvas_size, 16);

        let future = device_profile("Pixoo Future 2030");
        assert_eq!((future.family, future.screen_count, future.canvas_size), (DeviceFamily::Pixoo, 1, 64));
    }

    #[test]
    fn default_settings_are_disabled() {
        let cfg = McpServerSettings::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.port, app_settings::DEFAULT_MCP_PORT);
        assert!(cfg.token.is_empty());
    }

    #[test]
    fn origin_validation_blocks_dns_rebinding() {
        assert!(is_allowed_origin("http://localhost:1420"));
        assert!(is_allowed_origin("http://127.0.0.1:47636"));
        assert!(is_allowed_origin("http://[::1]:5173"));
        assert!(!is_allowed_origin("http://localhost.evil.com"));
        assert!(!is_allowed_origin("http://evil.com@localhost"));
        assert!(!is_allowed_origin("null"));
    }

    #[tokio::test]
    async fn enforces_auth_and_origin_and_session_lifecycle() {
        let tg = ok_device().await;
        let astro = ok_device().await;
        let pixoo = ok_device().await;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (addr, tx, handle) = spawn_server(
            test_shared(),
            test_devices(tg.address().to_string(), astro.address().to_string(), pixoo.address().to_string(), String::new()),
            mock_rpc_render(calls, 128),
        )
        .await;

        let init_body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        })
        .to_string();
        let (st, head, _) = send_raw(addr, "POST", "/mcp", &[("Content-Type", "application/json")], &init_body).await;
        assert_eq!(st, 401);
        assert!(header_value(&head, "www-authenticate").is_some());

        let auth = format!("Bearer {}", TEST_TOKEN);
        let (st, _, _) = send_raw(addr, "POST", "/mcp", &[("Origin", "http://evil.com"), ("Authorization", &auth)], &init_body).await;
        assert_eq!(st, 403);

        let (st, head, _) = send_raw(addr, "POST", "/mcp", &[("Content-Type", "application/json"), ("X-Api-Key", TEST_TOKEN)], &init_body).await;
        assert_eq!(st, 200);
        let sid = header_value(&head, "mcp-session-id").unwrap().to_string();

        let (st, _, _) = send_raw(addr, "DELETE", "/mcp", &[("Authorization", &auth), ("Mcp-Session-Id", &sid)], "").await;
        assert_eq!(st, 204);

        let (st, _, _) = send_raw(addr, "POST", "/mcp", &[("Authorization", &auth), ("Mcp-Session-Id", &sid)], r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#).await;
        assert_eq!(st, 404);

        let _ = tx.send(true);
        let _ = handle.await;
    }

    #[tokio::test]
    async fn unified_tools_work_across_times_gate_astrotoo_and_pixoo() {
        let tg = ok_device().await;
        let astro = ok_device().await;
        let pixoo = ok_device().await;
        let cloud = mock_cloud().await;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (addr, tx, handle) = spawn_server(
            test_shared(),
            test_devices(
                tg.address().to_string(),
                astro.address().to_string(),
                pixoo.address().to_string(),
                cloud.uri(),
            ),
            mock_rpc_render(Arc::clone(&calls), 128),
        )
        .await;

        // list_devices reports unified profile capabilities
        let (err, res, _) = call_tool_full(addr, "list_devices", json!({ "probe": true })).await;
        assert!(!err, "{res}");
        let devs = res["devices"].as_array().unwrap();
        assert_eq!(devs.len(), 3);
        assert_eq!(devs[0]["canvas_size"], 128);
        assert_eq!(devs[1]["canvas_size"], 480);
        assert_eq!(devs[2]["canvas_size"], 64);

        // send_screen_text with shapes, inline data bg, save: true, and preview image on Times Gate
        let bg_data = solid_png_data_url("#010203", 64).unwrap();
        let (err, res, imgs) = call_tool_full(
            addr,
            "send_screen_text",
            json!({
                "device": "Desk Gate",
                "screen_index": 1,
                "background": bg_data,
                "shapes": [
                    { "type": "rect", "x": 4, "y": 4, "width": 120, "height": 28, "fill": "#1e293b", "radius": 6 },
                    { "type": "progress_bar", "x": 8, "y": 80, "width": 112, "height": 10, "value": 42, "max": 100, "fill": "#22c55e" }
                ],
                "texts": [{ "text": "CPU 42%", "x": 64, "y": 10, "align": "center" }],
                "save": true
            }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["saved"], true);
        assert_eq!(res["temporary"], false);
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0]["mimeType"], "image/png");
        assert!(calls.lock().unwrap().iter().any(|(a, _)| a == "mcp_save_screen_config"));

        // Invalid shape rejected
        let (err, msg, _) = call_tool_full(
            addr,
            "send_screen_text",
            json!({ "device": "Desk Gate", "shapes": [{ "type": "triangle" }] }),
        )
        .await;
        assert!(err && msg.as_str().unwrap().contains("unsupported type"));

        // Pixoo 64 send_screen_text evaluates placeholder as snapshot with warning and sends RGB888 without LcdArray
        let (err, res, imgs) = call_tool_full(
            addr,
            "send_screen_text",
            json!({
                "device": "Pixoo Wall",
                "text": "CPU {cpu}%",
                "background": "#000000"
            }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["canvas_size"], 64);
        assert_eq!(imgs.len(), 1);
        assert!(res["warnings"].as_array().unwrap().len() >= 1);
        let pixoo_reqs = pixoo.received_requests().await.unwrap();
        let pixoo_body: Value = serde_json::from_slice(&pixoo_reqs.last().unwrap().body).unwrap();
        assert_eq!(pixoo_body["Command"], "Draw/SendHttpGif");
        assert!(pixoo_body.get("LcdArray").is_none());
        assert_eq!(pixoo_body["PicWidth"], 64);

        // AstroToo create then patch in place + save
        let (err, res, imgs) = call_tool_full(
            addr,
            "send_screen_text",
            json!({
                "device": "Astro Desk",
                "astrotoo_items": [{ "disp": 4, "x": 60, "y": 160, "w": 360, "h": 112, "size": 96, "color_1": "#fff" }],
                "watchface_name": "MCP Clock",
                "save": true
            }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["clock_id"], 77777);
        assert_eq!(res["saved"], true);
        assert_eq!(imgs.len(), 1);
        assert!(calls.lock().unwrap().iter().any(|(a, _)| a == "mcp_save_astrotoo_watchface"));

        let (err, res, _) = call_tool_full(
            addr,
            "send_screen_text",
            json!({
                "device": "Astro Desk",
                "text": "Hello",
                "watchface_name": "MCP Clock"
            }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["clock_id"], 77777);
        assert!(astro.received_requests().await.unwrap().iter().any(|r| r.url.path() == "/patch_local_clock"));

        // get_device_screens with include_preview on AstroToo
        let (err, res, imgs) = call_tool_full(
            addr,
            "get_device_screens",
            json!({ "device": "Astro Desk", "include_preview": true }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["preview_included"], true);
        assert_eq!(imgs.len(), 1);

        // send_screen_image with inline data on Pixoo 64 and local file on Times Gate
        let png = png_bytes(20, 20, [255, 100, 0]);
        let inline_data = format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(&png));
        let (err, res, imgs) = call_tool_full(
            addr,
            "send_screen_image",
            json!({ "device": "Pixoo Wall", "data": inline_data, "save": true }),
        )
        .await;
        assert!(!err, "{res}");
        assert_eq!(res["source"], "data");
        assert_eq!(res["saved"], true);
        assert_eq!(imgs.len(), 1);

        let (err, res, _) = call_tool_full(
            addr,
            "select_dial",
            json!({ "device": "Desk Gate", "clock_id": 625, "screen_index": 2 }),
        )
        .await;
        assert!(!err, "{res}");

        let _ = tx.send(true);
        let _ = handle.await;
    }
}
