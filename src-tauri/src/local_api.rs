//! Optional, token-protected local HTTP API server (#45) for scripts,
//! Home Assistant, OBS, CI pipelines, and other external integrations.
//!
//! Separate from `live_screen.rs`: off by default, binds to `127.0.0.1` unless
//! `allow_lan` is explicitly enabled (`0.0.0.0`), and requires a bearer /
//! `X-Api-Key` token on every endpoint.

use std::collections::HashMap;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};
use std::time::Duration;

use base64::{engine::general_purpose, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::app_settings::{self, LocalApiSettings};
use crate::draw_commands::{download_image_bytes, send_image_bytes, ImageFit};

pub const LOCAL_API_REQUEST_EVENT: &str = "local-api-request";

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const WEBVIEW_RPC_TIMEOUT: Duration = Duration::from_secs(20);
const MIN_PORT: u16 = 1024;

// ---------------------------------------------------------------------------
// Public & IPC types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiDeviceInfo {
    pub ip_address: String,
    pub name: String,
    pub device_type: String,
    pub device_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiProfileInfo {
    pub device_ip: String,
    pub profile_id: String,
    pub profile_name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LocalApiStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub allow_lan: bool,
    pub token: String,
    pub default_device_ip: Option<String>,
    pub bind_address: String,
    pub local_url: String,
    pub lan_url: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalApiSettingsUpdate {
    pub enabled: bool,
    pub port: u16,
    pub allow_lan: bool,
    pub default_device_ip: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalApiRequestEvent {
    pub request_id: u64,
    pub action: String,
    pub payload: Value,
}

// ---------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
struct ApiContext {
    config: LocalApiSettings,
    devices: Vec<ApiDeviceInfo>,
    profiles: Vec<ApiProfileInfo>,
}

#[derive(Default)]
struct ServerState {
    running: bool,
    error: Option<String>,
    shutdown_tx: Option<watch::Sender<bool>>,
    task: Option<JoinHandle<()>>,
}

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static CONTEXT: LazyLock<Arc<RwLock<ApiContext>>> =
    LazyLock::new(|| Arc::new(RwLock::new(ApiContext::default())));
static SERVER: LazyLock<tokio::sync::Mutex<ServerState>> =
    LazyLock::new(|| tokio::sync::Mutex::new(ServerState::default()));
static PENDING_RPC: LazyLock<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_RPC_ID: AtomicU64 = AtomicU64::new(1);

fn read_context() -> ApiContext {
    CONTEXT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn write_context<R>(f: impl FnOnce(&mut ApiContext) -> R) -> R {
    let mut guard = CONTEXT.write().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

fn lock_rpc() -> std::sync::MutexGuard<'static, HashMap<u64, oneshot::Sender<Result<Value, String>>>>
{
    PENDING_RPC.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn current_devices() -> Vec<ApiDeviceInfo> {
    read_context().devices
}

pub(crate) fn app_handle() -> Option<&'static AppHandle> {
    APP_HANDLE.get()
}

pub(crate) async fn call_webview_rpc_pub(action: String, payload: Value) -> Result<Value, String> {
    call_webview_rpc(action, payload).await
}

pub(crate) fn emit_event<S: Serialize + Clone>(event: &str, payload: S) {
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit(event, payload);
    }
}

// ---------------------------------------------------------------------------
// Token & networking helpers
// ---------------------------------------------------------------------------

pub(crate) fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("OS CSPRNG failed");
    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    hex
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.is_empty() || a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn detect_lan_ip(devices: &[ApiDeviceInfo]) -> Option<String> {
    let target_ip = devices
        .iter()
        .find_map(|d| {
            d.ip_address
                .split(':')
                .next()
                .and_then(|s| s.parse::<Ipv4Addr>().ok())
        })
        .filter(|ip| !ip.is_loopback());

    let probe_addr = target_ip.unwrap_or_else(|| Ipv4Addr::new(1, 1, 1, 1));
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect((probe_addr, 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => {
            Some(ip.to_string())
        }
        _ => None,
    }
}

fn bind_host(allow_lan: bool) -> &'static str {
    if allow_lan {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    }
}

fn build_status(ctx: &ApiContext, running: bool, error: Option<String>) -> LocalApiStatus {
    let bind = bind_host(ctx.config.allow_lan);
    let port = ctx.config.port;
    let lan_url = if ctx.config.allow_lan {
        detect_lan_ip(&ctx.devices).map(|ip| format!("http://{}:{}", ip, port))
    } else {
        None
    };

    LocalApiStatus {
        enabled: ctx.config.enabled,
        running,
        port,
        allow_lan: ctx.config.allow_lan,
        token: ctx.config.token.clone(),
        default_device_ip: ctx.config.default_device_ip.clone(),
        bind_address: format!("{}:{}", bind, port),
        local_url: format!("http://127.0.0.1:{}", port),
        lan_url,
        error,
    }
}

// ---------------------------------------------------------------------------
// Lifecycle
// ---------------------------------------------------------------------------

/// Initializes global state from persisted settings. Only binds a socket when
/// `enabled` is `true` (it is `false` by default).
pub fn init(app: AppHandle) {
    let _ = APP_HANDLE.set(app);
    let mut settings = app_settings::get_local_api_settings();
    if settings.enabled && settings.token.is_empty() {
        settings.token = generate_token();
        app_settings::save_local_api_settings(settings.clone());
    }
    let should_start = settings.enabled;
    write_context(|ctx| {
        ctx.config = settings;
    });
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

    let config = read_context().config;
    if !config.enabled {
        return (false, None);
    }

    let addr = format!("{}:{}", bind_host(config.allow_lan), config.port);
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(err) => {
            let msg = format!("Failed to bind {}: {}", addr, err);
            state.error = Some(msg.clone());
            return (false, Some(msg));
        }
    };

    let (tx, rx) = watch::channel(false);
    let task = tokio::spawn(serve_loop(listener, rx, Arc::clone(&CONTEXT), ArcRpc::Tauri));
    state.shutdown_tx = Some(tx);
    state.task = Some(task);
    state.running = true;
    state.error = None;
    (true, None)
}

// ---------------------------------------------------------------------------
// RPC bridge to the WebView (for canvas text rendering and profile switching)
// ---------------------------------------------------------------------------

type RpcFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

trait RpcExecutor: Send + Sync + Clone + 'static {
    fn call(&self, action: String, payload: Value) -> RpcFuture;
}

#[derive(Clone)]
enum ArcRpc {
    Tauri,
    #[cfg(test)]
    Mock(std::sync::Arc<dyn Fn(String, Value) -> RpcFuture + Send + Sync>),
}

impl RpcExecutor for ArcRpc {
    fn call(&self, action: String, payload: Value) -> RpcFuture {
        match self {
            ArcRpc::Tauri => Box::pin(call_webview_rpc(action, payload)),
            #[cfg(test)]
            ArcRpc::Mock(f) => f(action, payload),
        }
    }
}

async fn call_webview_rpc(action: String, payload: Value) -> Result<Value, String> {
    let Some(app) = APP_HANDLE.get() else {
        return Err("App handle is not initialized".to_string());
    };
    let request_id = NEXT_RPC_ID.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    lock_rpc().insert(request_id, tx);

    if let Err(err) = app.emit(
        LOCAL_API_REQUEST_EVENT,
        LocalApiRequestEvent {
            request_id,
            action,
            payload,
        },
    ) {
        lock_rpc().remove(&request_id);
        return Err(format!("Failed to emit webview event: {}", err));
    }

    match tokio::time::timeout(WEBVIEW_RPC_TIMEOUT, rx).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => Err("Webview dropped the request".to_string()),
        Err(_) => {
            lock_rpc().remove(&request_id);
            Err("Timed out waiting for webview response".to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP server loop
// ---------------------------------------------------------------------------

async fn serve_loop<R: RpcExecutor>(
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
    ctx_store: Arc<RwLock<ApiContext>>,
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
                        let ctx_clone = Arc::clone(&ctx_store);
                        let rpc_clone = rpc.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, ctx_clone, rpc_clone).await;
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

pub(crate) struct HttpRequest {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) query: HashMap<String, String>,
    pub(crate) headers: HashMap<String, String>,
    pub(crate) body: Vec<u8>,
}

struct HttpResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn json(status: u16, reason: &'static str, value: Value) -> Self {
        Self {
            status,
            reason,
            headers: Vec::new(),
            body: value.to_string().into_bytes(),
        }
    }

    fn json_with_header(
        status: u16,
        reason: &'static str,
        name: &'static str,
        header_val: impl Into<String>,
        value: Value,
    ) -> Self {
        Self {
            status,
            reason,
            headers: vec![(name, header_val.into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn err(status: u16, reason: &'static str, message: impl Into<String>) -> Self {
        Self::json(status, reason, json!({ "ok": false, "error": message.into() }))
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
            self.status,
            self.reason,
            self.body.len()
        );
        for (name, val) in self.headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(&val);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

#[derive(Debug)]
pub(crate) enum ReadRequestError {
    BadRequest(&'static str),
    PayloadTooLarge,
    Timeout,
    Closed,
}

async fn handle_connection<R: RpcExecutor>(
    mut stream: TcpStream,
    ctx_store: Arc<RwLock<ApiContext>>,
    rpc: R,
) -> std::io::Result<()> {
    let response = match read_http_request(&mut stream).await {
        Ok(req) => {
            let ctx = ctx_store.read().unwrap_or_else(|e| e.into_inner()).clone();
            route_request(&req, &ctx, &rpc).await
        }
        Err(ReadRequestError::BadRequest(msg)) => HttpResponse::err(400, "Bad Request", msg),
        Err(ReadRequestError::PayloadTooLarge) => {
            HttpResponse::err(413, "Payload Too Large", "Request body exceeds 10 MiB limit")
        }
        Err(ReadRequestError::Timeout) => {
            HttpResponse::err(408, "Request Timeout", "Request timed out")
        }
        Err(ReadRequestError::Closed) => return Ok(()),
    };

    let _ = stream.write_all(&response.into_bytes()).await;
    let _ = stream.shutdown().await;
    Ok(())
}

pub(crate) async fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, ReadRequestError> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];

    let header_end = tokio::time::timeout(REQUEST_TIMEOUT, async {
        loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                return Ok(pos + 4);
            }
            if buf.len() > MAX_HEADER_BYTES {
                return Err(ReadRequestError::BadRequest("Headers too large"));
            }
            let n = stream.read(&mut chunk).await.map_err(|_| ReadRequestError::Closed)?;
            if n == 0 {
                return Err(ReadRequestError::Closed);
            }
            buf.extend_from_slice(&chunk[..n]);
        }
    })
    .await
    .map_err(|_| ReadRequestError::Timeout)??;

    let head = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| ReadRequestError::BadRequest("Invalid UTF-8 in HTTP headers"))?;
    let mut lines = head.split("\r\n");
    let request_line = lines
        .next()
        .ok_or(ReadRequestError::BadRequest("Empty request line"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(ReadRequestError::BadRequest("Missing HTTP method"))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or(ReadRequestError::BadRequest("Missing request target"))?;
    let _version = parts
        .next()
        .ok_or(ReadRequestError::BadRequest("Missing HTTP version"))?;

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let path = raw_path.to_string();
    let query = raw_query.map(parse_query).unwrap_or_default();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(ReadRequestError::BadRequest("Malformed header line"));
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
    }

    let is_chunked = headers
        .get("transfer-encoding")
        .map(|v| {
            v.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
        })
        .unwrap_or(false);

    let content_length = match headers.get("content-length") {
        Some(v) => Some(
            v.parse::<usize>()
                .map_err(|_| ReadRequestError::BadRequest("Invalid Content-Length"))?,
        ),
        None => None,
    };

    if let Some(len) = content_length {
        if len > MAX_BODY_BYTES {
            return Err(ReadRequestError::PayloadTooLarge);
        }
    }

    // Handle `Expect: 100-continue` (e.g. `curl -F` / `--data-binary`) so clients don't stall.
    if headers
        .get("expect")
        .map(|v| v.eq_ignore_ascii_case("100-continue"))
        .unwrap_or(false)
    {
        stream
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .await
            .map_err(|_| ReadRequestError::Closed)?;
    }

    let remainder = buf[header_end..].to_vec();
    let body = tokio::time::timeout(REQUEST_TIMEOUT, async {
        if is_chunked {
            read_chunked_body(stream, remainder).await
        } else if let Some(len) = content_length {
            read_fixed_body(stream, remainder, len).await
        } else {
            Ok(Vec::new())
        }
    })
    .await
    .map_err(|_| ReadRequestError::Timeout)??;

    Ok(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

async fn read_fixed_body(
    stream: &mut TcpStream,
    mut body: Vec<u8>,
    content_length: usize,
) -> Result<Vec<u8>, ReadRequestError> {
    if content_length > MAX_BODY_BYTES {
        return Err(ReadRequestError::PayloadTooLarge);
    }
    if body.len() >= content_length {
        body.truncate(content_length);
        return Ok(body);
    }
    body.reserve(content_length - body.len());
    let mut chunk = [0u8; 8192];
    while body.len() < content_length {
        let to_read = (content_length - body.len()).min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .await
            .map_err(|_| ReadRequestError::Closed)?;
        if n == 0 {
            return Err(ReadRequestError::BadRequest("Unexpected end of request body"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Ok(body)
}

async fn read_chunked_body(
    stream: &mut TcpStream,
    initial: Vec<u8>,
) -> Result<Vec<u8>, ReadRequestError> {
    let mut raw = initial;
    let mut tmp = [0u8; 8192];

    loop {
        if let Some(decoded) = try_decode_chunked(&raw)? {
            return Ok(decoded);
        }
        if raw.len() > MAX_BODY_BYTES + MAX_HEADER_BYTES {
            return Err(ReadRequestError::PayloadTooLarge);
        }
        let n = stream
            .read(&mut tmp)
            .await
            .map_err(|_| ReadRequestError::Closed)?;
        if n == 0 {
            return Err(ReadRequestError::BadRequest("Incomplete chunked body"));
        }
        raw.extend_from_slice(&tmp[..n]);
    }
}

/// Attempts to decode a complete HTTP/1.1 chunked body.
/// Returns `Ok(None)` when more bytes are still needed.
fn try_decode_chunked(raw: &[u8]) -> Result<Option<Vec<u8>>, ReadRequestError> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    loop {
        let Some(rel_end) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let line_bytes = &raw[pos..pos + rel_end];
        let line = std::str::from_utf8(line_bytes)
            .map_err(|_| ReadRequestError::BadRequest("Invalid chunk size line"))?;
        let size_str = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16)
            .map_err(|_| ReadRequestError::BadRequest("Invalid chunk size"))?;
        pos += rel_end + 2;

        if size == 0 {
            // Expect trailing CRLF (or trailers ending with CRLFCRLF).
            if raw[pos..].starts_with(b"\r\n") {
                return Ok(Some(out));
            }
            if raw[pos..].windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(Some(out));
            }
            return Ok(None);
        }

        if out.len().saturating_add(size) > MAX_BODY_BYTES {
            return Err(ReadRequestError::PayloadTooLarge);
        }
        if raw.len() < pos + size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&raw[pos..pos + size]);
        if &raw[pos + size..pos + size + 2] != b"\r\n" {
            return Err(ReadRequestError::BadRequest("Missing CRLF after chunk data"));
        }
        pos += size + 2;
    }
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k, true), percent_decode(v, true));
    }
    map
}

#[derive(Debug, PartialEq, Eq)]
struct MultipartPart {
    name: String,
    filename: Option<String>,
    content_type: Option<String>,
    data: Vec<u8>,
}

fn extract_boundary(content_type: &str) -> Option<String> {
    for param in content_type.split(';').skip(1) {
        let trimmed = param.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("boundary") {
                let val = v.trim().trim_matches('"');
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn extract_disposition_param(header: &str, key: &str) -> Option<String> {
    for param in header.split(';').skip(1) {
        let trimmed = param.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_multipart(body: &[u8], content_type: &str) -> Result<Vec<MultipartPart>, String> {
    let boundary = extract_boundary(content_type)
        .ok_or_else(|| "Missing multipart boundary".to_string())?;
    let delimiter = format!("--{}", boundary).into_bytes();
    let mut parts = Vec::new();
    let mut pos = match find_bytes(body, &delimiter) {
        Some(idx) => idx + delimiter.len(),
        None => return Err("Multipart boundary not found in body".to_string()),
    };

    loop {
        if body[pos..].starts_with(b"--") {
            break;
        }
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        } else if body[pos..].starts_with(b"\n") {
            pos += 1;
        } else {
            break;
        }

        let Some(next_delim_rel) = find_bytes(&body[pos..], &delimiter) else {
            return Err("Unterminated multipart section".to_string());
        };
        let mut section = &body[pos..pos + next_delim_rel];
        pos += next_delim_rel + delimiter.len();

        // Strip single CRLF/LF immediately preceding the next boundary.
        if section.ends_with(b"\r\n") {
            section = &section[..section.len() - 2];
        } else if section.ends_with(b"\n") {
            section = &section[..section.len() - 1];
        }

        let Some(header_end) = find_bytes(section, b"\r\n\r\n") else {
            continue;
        };
        let header_str = String::from_utf8_lossy(&section[..header_end]);
        let data = section[header_end + 4..].to_vec();

        let mut name = None;
        let mut filename = None;
        let mut part_ct = None;
        for line in header_str.split("\r\n") {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                let v = v.trim();
                if k.eq_ignore_ascii_case("content-disposition") {
                    name = extract_disposition_param(v, "name");
                    filename = extract_disposition_param(v, "filename");
                } else if k.eq_ignore_ascii_case("content-type") {
                    part_ct = Some(v.to_string());
                }
            }
        }
        if let Some(name) = name {
            parts.push(MultipartPart {
                name,
                filename,
                content_type: part_ct,
                data,
            });
        }
    }

    Ok(parts)
}

fn is_ipv4_or_host_port(value: &str) -> bool {
    value.parse::<Ipv4Addr>().is_ok() || value.parse::<SocketAddrV4>().is_ok()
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
    false
}

fn find_device<'a>(ctx: &'a ApiContext, selector: &str) -> Option<&'a ApiDeviceInfo> {
    let trimmed = selector.trim();
    ctx.devices.iter().find(|d| {
        d.ip_address == trimmed
            || d.name.eq_ignore_ascii_case(trimmed)
            || d.device_id
                .map(|id| id.to_string() == trimmed)
                .unwrap_or(false)
    })
}

fn resolve_device(
    ctx: &ApiContext,
    req: &HttpRequest,
    json_device: Option<&str>,
    prefer_times_gate: bool,
) -> Result<ApiDeviceInfo, HttpResponse> {
    let explicit = json_device
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| req.query.get("device").map(|s| s.trim()).filter(|s| !s.is_empty()))
        .or_else(|| req.headers.get("x-device").map(|s| s.trim()).filter(|s| !s.is_empty()));

    if let Some(selector) = explicit {
        if let Some(found) = find_device(ctx, selector) {
            return Ok(found.clone());
        }
        if is_ipv4_or_host_port(selector) {
            return Ok(ApiDeviceInfo {
                ip_address: selector.to_string(),
                name: selector.to_string(),
                device_type: String::new(),
                device_id: None,
            });
        }
        return Err(HttpResponse::err(
            404,
            "Not Found",
            format!("Device '{}' not found", selector),
        ));
    }

    if let Some(default_ip) = ctx
        .config
        .default_device_ip
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(found) = find_device(ctx, default_ip) {
            return Ok(found.clone());
        }
        if is_ipv4_or_host_port(default_ip) {
            return Ok(ApiDeviceInfo {
                ip_address: default_ip.to_string(),
                name: default_ip.to_string(),
                device_type: String::new(),
                device_id: None,
            });
        }
    }

    if prefer_times_gate {
        if let Some(tg) = ctx.devices.iter().find(|d| d.device_type == "Times Gate") {
            return Ok(tg.clone());
        }
    }
    if let Some(first) = ctx.devices.first() {
        return Ok(first.clone());
    }

    Err(HttpResponse::err(
        400,
        "Bad Request",
        "No target device available. Specify ?device=<ip> or configure a default device.",
    ))
}

fn parse_screen_number(raw: &str) -> Result<u32, HttpResponse> {
    match raw.parse::<u32>() {
        Ok(n @ 1..=5) => Ok(n),
        _ => Err(HttpResponse::err(
            400,
            "Bad Request",
            "Screen number must be 1..5",
        )),
    }
}

fn is_astrotoo(device: &ApiDeviceInfo) -> bool {
    device.device_type == "AstroToo"
}

fn parse_fit(raw: Option<&str>) -> Result<ImageFit, HttpResponse> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("cover") => Ok(ImageFit::Cover),
        Some("contain") => Ok(ImageFit::Contain),
        Some("stretch") => Ok(ImageFit::Stretch),
        Some(other) => Err(HttpResponse::err(
            400,
            "Bad Request",
            format!("Invalid fit '{}', expected cover, contain, or stretch", other),
        )),
    }
}

fn decode_base64_raw(data: &str) -> Result<Vec<u8>, String> {
    let b64 = data.split_once(";base64,").map_or(data, |(_, rest)| rest);
    general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("Invalid base64 image data: {}", e))
}

fn parse_bool_value(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_i64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        },
        Value::String(s) => parse_bool_str(s),
        _ => None,
    }
}

fn parse_bool_str(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn content_type_header(req: &HttpRequest) -> &str {
    req.headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("")
}

fn is_json_content_type(ct: &str) -> bool {
    ct.split(';')
        .next()
        .map(|m| m.trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Routing & handlers
// ---------------------------------------------------------------------------

async fn route_request<R: RpcExecutor>(
    req: &HttpRequest,
    ctx: &ApiContext,
    rpc: &R,
) -> HttpResponse {
    if !check_auth(req, &ctx.config.token) {
        return HttpResponse::json_with_header(
            401,
            "Unauthorized",
            "WWW-Authenticate",
            "Bearer",
            json!({ "ok": false, "error": "Unauthorized" }),
        );
    }

    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["status"] => {
            if req.method != "GET" {
                return HttpResponse::err(405, "Method Not Allowed", "Use GET /status");
            }
            handle_status(ctx)
        }
        ["devices"] => {
            if req.method != "GET" {
                return HttpResponse::err(405, "Method Not Allowed", "Use GET /devices");
            }
            HttpResponse::json(
                200,
                "OK",
                json!({
                    "ok": true,
                    "default_device": ctx.config.default_device_ip,
                    "devices": ctx.devices,
                }),
            )
        }
        ["profiles"] => {
            if req.method != "GET" {
                return HttpResponse::err(405, "Method Not Allowed", "Use GET /profiles");
            }
            handle_profiles(req, ctx)
        }
        ["brightness"] => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /brightness");
            }
            handle_brightness(req, ctx).await
        }
        ["power"] => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /power");
            }
            handle_power(req, ctx).await
        }
        ["screen", n, "image"] => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /screen/<1-5>/image");
            }
            handle_screen_image(req, ctx, n).await
        }
        ["screen", n, "text"] => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /screen/<1-5>/text");
            }
            handle_screen_text(req, ctx, n, rpc).await
        }
        ["profile"] => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /profile");
            }
            handle_profile(req, ctx, None, rpc).await
        }
        ["profile", name] if !name.is_empty() => {
            if req.method != "POST" {
                return HttpResponse::err(405, "Method Not Allowed", "Use POST /profile/<name>");
            }
            let decoded = percent_decode(name, false);
            handle_profile(req, ctx, Some(decoded), rpc).await
        }
        _ => HttpResponse::err(404, "Not Found", format!("Unknown endpoint: {}", req.path)),
    }
}

fn handle_status(ctx: &ApiContext) -> HttpResponse {
    HttpResponse::json(
        200,
        "OK",
        json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "default_device": ctx.config.default_device_ip,
            "devices": ctx.devices,
            "profiles": ctx.profiles,
        }),
    )
}

fn handle_profiles(req: &HttpRequest, ctx: &ApiContext) -> HttpResponse {
    let filter_device = req
        .query
        .get("device")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let profiles: Vec<&ApiProfileInfo> = if let Some(selector) = filter_device {
        let resolved_ip = find_device(ctx, selector)
            .map(|d| d.ip_address.as_str())
            .unwrap_or(selector);
        ctx.profiles
            .iter()
            .filter(|p| p.device_ip == resolved_ip)
            .collect()
    } else {
        ctx.profiles.iter().collect()
    };

    HttpResponse::json(200, "OK", json!({ "ok": true, "profiles": profiles }))
}

async fn handle_brightness(req: &HttpRequest, ctx: &ApiContext) -> HttpResponse {
    let ct = content_type_header(req);
    let (brightness_raw, json_device): (i64, Option<String>) = if is_json_content_type(ct)
        || (ct.is_empty() && req.body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'))
    {
        let Ok(val) = serde_json::from_slice::<Value>(&req.body) else {
            return HttpResponse::err(400, "Bad Request", "Invalid JSON body");
        };
        let Some(num) = val
            .get("brightness")
            .or_else(|| val.get("value"))
            .and_then(Value::as_i64)
        else {
            return HttpResponse::err(400, "Bad Request", "Missing numeric 'brightness' field");
        };
        let dev = val.get("device").and_then(Value::as_str).map(String::from);
        (num, dev)
    } else {
        let text = String::from_utf8_lossy(&req.body);
        let Ok(num) = text.trim().parse::<i64>() else {
            return HttpResponse::err(
                400,
                "Bad Request",
                "Expected JSON {\"brightness\": 0..100} or plain integer",
            );
        };
        (num, None)
    };

    if !(0..=100).contains(&brightness_raw) {
        return HttpResponse::err(400, "Bad Request", "Brightness must be between 0 and 100");
    }
    let brightness = brightness_raw as u8;

    let device = match resolve_device(ctx, req, json_device.as_deref(), false) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    let result = if is_astrotoo(&device) {
        crate::astrotoo_commands::set_astrotoo_brightness(
            &device.ip_address,
            device.device_id,
            brightness,
        )
        .await
    } else {
        crate::device_commands::set_brightness(device.ip_address.clone(), brightness.into()).await
    };

    match result {
        Ok(()) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": device.ip_address,
                "brightness": brightness,
            }),
        ),
        Err(err) => HttpResponse::err(502, "Bad Gateway", err),
    }
}

async fn handle_power(req: &HttpRequest, ctx: &ApiContext) -> HttpResponse {
    let ct = content_type_header(req);
    let (on, json_device): (bool, Option<String>) = if is_json_content_type(ct)
        || (ct.is_empty() && req.body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'))
    {
        let Ok(val) = serde_json::from_slice::<Value>(&req.body) else {
            return HttpResponse::err(400, "Bad Request", "Invalid JSON body");
        };
        let Some(on_val) = val
            .get("on")
            .or_else(|| val.get("power"))
            .or_else(|| val.get("value"))
            .and_then(parse_bool_value)
        else {
            return HttpResponse::err(
                400,
                "Bad Request",
                "Missing boolean 'on' field (or 0/1)",
            );
        };
        let dev = val.get("device").and_then(Value::as_str).map(String::from);
        (on_val, dev)
    } else {
        let text = String::from_utf8_lossy(&req.body);
        let Some(on_val) = parse_bool_str(&text) else {
            return HttpResponse::err(
                400,
                "Bad Request",
                "Expected JSON {\"on\": true|false} or plain text on|off|true|false|1|0",
            );
        };
        (on_val, None)
    };

    let device = match resolve_device(ctx, req, json_device.as_deref(), false) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    let result = if is_astrotoo(&device) {
        crate::astrotoo_commands::set_astrotoo_screen_on(&device.ip_address, device.device_id, on)
            .await
    } else {
        crate::device_commands::set_switch_screen(device.ip_address.clone(), u8::from(on).into())
            .await
    };

    match result {
        Ok(()) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": device.ip_address,
                "on": on,
            }),
        ),
        Err(err) => HttpResponse::err(502, "Bad Gateway", err),
    }
}

async fn handle_screen_image(req: &HttpRequest, ctx: &ApiContext, raw_screen: &str) -> HttpResponse {
    let screen = match parse_screen_number(raw_screen) {
        Ok(n) => n,
        Err(resp) => return resp,
    };
    let screen_index = screen - 1;
    let ct = content_type_header(req);
    let ct_lower = ct.to_ascii_lowercase();

    let mut json_device: Option<String> = None;
    let mut fit_raw: Option<String> = req.query.get("fit").cloned();

    let image_bytes: Vec<u8> = if ct_lower.starts_with("multipart/form-data") {
        let parts = match parse_multipart(&req.body, ct) {
            Ok(p) => p,
            Err(err) => return HttpResponse::err(400, "Bad Request", err),
        };
        let mut found_file: Option<Vec<u8>> = None;
        for part in parts {
            match part.name.as_str() {
                "file" | "image" => {
                    found_file = Some(part.data);
                }
                "fit" => {
                    fit_raw = Some(String::from_utf8_lossy(&part.data).trim().to_string());
                }
                "device" => {
                    let s = String::from_utf8_lossy(&part.data).trim().to_string();
                    if !s.is_empty() {
                        json_device = Some(s);
                    }
                }
                _ => {}
            }
        }
        let Some(bytes) = found_file else {
            return HttpResponse::err(
                400,
                "Bad Request",
                "Multipart body must contain a 'file' or 'image' field",
            );
        };
        bytes
    } else if is_json_content_type(ct) {
        let Ok(val) = serde_json::from_slice::<Value>(&req.body) else {
            return HttpResponse::err(400, "Bad Request", "Invalid JSON body");
        };
        if let Some(d) = val.get("device").and_then(Value::as_str) {
            json_device = Some(d.to_string());
        }
        if let Some(f) = val.get("fit").and_then(Value::as_str) {
            fit_raw = Some(f.to_string());
        }
        if let Some(data) = val
            .get("image")
            .or_else(|| val.get("data"))
            .and_then(Value::as_str)
        {
            match decode_base64_raw(data) {
                Ok(b) => b,
                Err(err) => return HttpResponse::err(400, "Bad Request", err),
            }
        } else if let Some(url) = val.get("url").and_then(Value::as_str) {
            match download_image_bytes(url).await {
                Ok(b) => b,
                Err(err) => return HttpResponse::err(400, "Bad Request", err),
            }
        } else {
            return HttpResponse::err(
                400,
                "Bad Request",
                "JSON body must include 'image', 'data', or 'url'",
            );
        }
    } else {
        if req.body.is_empty() {
            return HttpResponse::err(400, "Bad Request", "Empty image body");
        }
        req.body.clone()
    };

    let fit = match parse_fit(fit_raw.as_deref()) {
        Ok(f) => f,
        Err(resp) => return resp,
    };

    let device = match resolve_device(ctx, req, json_device.as_deref(), true) {
        Ok(d) => d,
        Err(resp) => return resp,
    };
    if is_astrotoo(&device) {
        return HttpResponse::err(
            400,
            "Bad Request",
            "Per-screen image upload is not supported on AstroToo",
        );
    }

    match send_image_bytes(&device.ip_address, screen_index, image_bytes, fit).await {
        Ok(Some(anim)) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": device.ip_address,
                "screen": screen,
                "frames": anim.sent_frames,
                "truncated": anim.truncated,
            }),
        ),
        Ok(None) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": device.ip_address,
                "screen": screen,
            }),
        ),
        Err(err) => HttpResponse::err(502, "Bad Gateway", err),
    }
}

async fn handle_screen_text<R: RpcExecutor>(
    req: &HttpRequest,
    ctx: &ApiContext,
    raw_screen: &str,
    rpc: &R,
) -> HttpResponse {
    let screen = match parse_screen_number(raw_screen) {
        Ok(n) => n,
        Err(resp) => return resp,
    };
    let screen_index = screen - 1;
    let ct = content_type_header(req);

    let mut payload_obj = if is_json_content_type(ct)
        || (ct.is_empty() && req.body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'))
    {
        match serde_json::from_slice::<Value>(&req.body) {
            Ok(Value::Object(map)) => map,
            _ => return HttpResponse::err(400, "Bad Request", "Expected JSON object body"),
        }
    } else {
        let text = String::from_utf8_lossy(&req.body).into_owned();
        let mut map = serde_json::Map::new();
        map.insert("text".to_string(), Value::String(text));
        map
    };

    let text_valid = payload_obj
        .get("text")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !text_valid {
        return HttpResponse::err(400, "Bad Request", "Field 'text' must be a non-empty string");
    }

    let json_device = payload_obj
        .get("device")
        .and_then(Value::as_str)
        .map(String::from);

    let device = match resolve_device(ctx, req, json_device.as_deref(), true) {
        Ok(d) => d,
        Err(resp) => return resp,
    };
    if is_astrotoo(&device) {
        return HttpResponse::err(
            400,
            "Bad Request",
            "Per-screen text rendering is not supported on AstroToo",
        );
    }

    payload_obj.insert("device_ip".to_string(), Value::String(device.ip_address.clone()));
    payload_obj.insert("screen_index".to_string(), json!(screen_index));

    match rpc.call("screen_text".to_string(), Value::Object(payload_obj)).await {
        Ok(_) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": device.ip_address,
                "screen": screen,
            }),
        ),
        Err(err) => HttpResponse::err(502, "Bad Gateway", err),
    }
}

async fn handle_profile<R: RpcExecutor>(
    req: &HttpRequest,
    ctx: &ApiContext,
    path_name: Option<String>,
    rpc: &R,
) -> HttpResponse {
    let mut json_device: Option<String> = None;
    let profile_name = if let Some(name) = path_name {
        if !req.body.is_empty() && is_json_content_type(content_type_header(req)) {
            if let Ok(val) = serde_json::from_slice::<Value>(&req.body) {
                json_device = val.get("device").and_then(Value::as_str).map(String::from);
            }
        }
        name
    } else {
        let Ok(val) = serde_json::from_slice::<Value>(&req.body) else {
            return HttpResponse::err(400, "Bad Request", "Invalid JSON body");
        };
        json_device = val.get("device").and_then(Value::as_str).map(String::from);
        let Some(name) = val.get("name").and_then(Value::as_str).map(str::trim) else {
            return HttpResponse::err(400, "Bad Request", "Missing 'name' field");
        };
        name.to_string()
    };

    if profile_name.trim().is_empty() {
        return HttpResponse::err(400, "Bad Request", "Profile name cannot be empty");
    }

    let has_explicit_device = json_device
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some()
        || req
            .query
            .get("device")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .is_some()
        || req
            .headers
            .get("x-device")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .is_some();

    let needle = profile_name.trim();
    let matched: Option<ApiProfileInfo> = if has_explicit_device {
        let device = match resolve_device(ctx, req, json_device.as_deref(), true) {
            Ok(d) => d,
            Err(resp) => return resp,
        };
        ctx.profiles
            .iter()
            .find(|p| {
                p.device_ip == device.ip_address
                    && (p.profile_name.eq_ignore_ascii_case(needle) || p.profile_id == needle)
            })
            .cloned()
    } else {
        // Try default / preferred device first, then fall back to a unique match across all devices.
        let preferred_ip = resolve_device(ctx, req, None, true)
            .ok()
            .map(|d| d.ip_address);
        let on_preferred = preferred_ip.as_deref().and_then(|ip| {
            ctx.profiles.iter().find(|p| {
                p.device_ip == ip
                    && (p.profile_name.eq_ignore_ascii_case(needle) || p.profile_id == needle)
            })
        });
        if let Some(p) = on_preferred {
            Some(p.clone())
        } else {
            let matches: Vec<&ApiProfileInfo> = ctx
                .profiles
                .iter()
                .filter(|p| p.profile_name.eq_ignore_ascii_case(needle) || p.profile_id == needle)
                .collect();
            if matches.len() == 1 {
                Some(matches[0].clone())
            } else if matches.len() > 1 {
                return HttpResponse::err(
                    400,
                    "Bad Request",
                    format!(
                        "Profile '{}' exists on multiple devices; specify ?device=<ip>",
                        needle
                    ),
                );
            } else {
                None
            }
        }
    };

    let Some(profile) = matched else {
        return HttpResponse::err(
            404,
            "Not Found",
            format!("Profile '{}' not found", needle),
        );
    };

    match rpc
        .call(
            "apply_profile".to_string(),
            json!({
                "device_ip": profile.device_ip,
                "profile_id": profile.profile_id,
            }),
        )
        .await
    {
        Ok(_) => HttpResponse::json(
            200,
            "OK",
            json!({
                "ok": true,
                "device": profile.device_ip,
                "profile": profile.profile_name,
                "profile_id": profile.profile_id,
            }),
        ),
        Err(err) => HttpResponse::err(502, "Bad Gateway", err),
    }
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_local_api_status() -> LocalApiStatus {
    let (running, error) = {
        let state = SERVER.lock().await;
        (state.running, state.error.clone())
    };
    let ctx = read_context();
    build_status(&ctx, running, error)
}

#[tauri::command]
pub async fn update_local_api_settings(
    settings: LocalApiSettingsUpdate,
) -> Result<LocalApiStatus, String> {
    if settings.port < MIN_PORT {
        return Err(format!("Port must be between {} and 65535", MIN_PORT));
    }

    let next_config = write_context(|ctx| {
        ctx.config.enabled = settings.enabled;
        ctx.config.port = settings.port;
        ctx.config.allow_lan = settings.allow_lan;
        ctx.config.default_device_ip = settings
            .default_device_ip
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if ctx.config.token.is_empty() {
            ctx.config.token = generate_token();
        }
        ctx.config.clone()
    });
    app_settings::save_local_api_settings(next_config);

    let (running, error) = apply_server_state().await;
    let ctx = read_context();
    Ok(build_status(&ctx, running, error))
}

#[tauri::command]
pub async fn regenerate_local_api_token() -> Result<LocalApiStatus, String> {
    let next_config = write_context(|ctx| {
        ctx.config.token = generate_token();
        ctx.config.clone()
    });
    app_settings::save_local_api_settings(next_config);

    let (running, error) = {
        let state = SERVER.lock().await;
        (state.running, state.error.clone())
    };
    let ctx = read_context();
    Ok(build_status(&ctx, running, error))
}

#[tauri::command]
pub fn sync_local_api_context(devices: Vec<ApiDeviceInfo>, profiles: Vec<ApiProfileInfo>) {
    write_context(|ctx| {
        ctx.devices = devices;
        ctx.profiles = profiles;
    });
}

#[tauri::command]
pub fn respond_local_api_request(
    request_id: u64,
    ok: bool,
    result: Option<Value>,
    error: Option<String>,
) {
    if let Some(tx) = lock_rpc().remove(&request_id) {
        let outcome = if ok {
            Ok(result.unwrap_or(Value::Null))
        } else {
            Err(error.unwrap_or_else(|| "Request failed in webview".to_string()))
        };
        let _ = tx.send(outcome);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex as StdMutex};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEST_TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn mock_rpc(
        calls: Arc<StdMutex<Vec<(String, Value)>>>,
        result: Result<Value, String>,
    ) -> ArcRpc {
        ArcRpc::Mock(Arc::new(move |action, payload| {
            calls.lock().unwrap().push((action, payload));
            let res = result.clone();
            Box::pin(async move { res })
        }))
    }

    async fn spawn_test_server(
        ctx: ApiContext,
        rpc: ArcRpc,
    ) -> (SocketAddr, watch::Sender<bool>, JoinHandle<()>) {
        let ctx_store = Arc::new(RwLock::new(ctx));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = watch::channel(false);
        let handle = tokio::spawn(serve_loop(listener, rx, ctx_store, rpc));
        (addr, tx, handle)
    }

    fn png_bytes(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageOutputFormat::Png).unwrap();
        out.into_inner()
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

    async fn ok_device_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .mount(&server)
            .await;
        server
    }

    fn test_context(tg_addr: String, astro_addr: String) -> ApiContext {
        ApiContext {
            config: LocalApiSettings {
                enabled: true,
                port: 0,
                allow_lan: false,
                token: TEST_TOKEN.to_string(),
                default_device_ip: None,
            },
            devices: vec![
                ApiDeviceInfo {
                    ip_address: tg_addr.clone(),
                    name: "Desk Gate".to_string(),
                    device_type: "Times Gate".to_string(),
                    device_id: Some(300012345),
                },
                ApiDeviceInfo {
                    ip_address: astro_addr,
                    name: "Astro Cube".to_string(),
                    device_type: "AstroToo".to_string(),
                    device_id: Some(300396998),
                },
            ],
            profiles: vec![
                ApiProfileInfo {
                    device_ip: tg_addr.clone(),
                    profile_id: "p-work".to_string(),
                    profile_name: "Work".to_string(),
                    active: true,
                },
                ApiProfileInfo {
                    device_ip: tg_addr,
                    profile_id: "p-ru".to_string(),
                    profile_name: "Работа".to_string(),
                    active: false,
                },
            ],
        }
    }

    #[test]
    fn token_generation_and_constant_time_eq() {
        let t1 = generate_token();
        let t2 = generate_token();
        assert_eq!(t1.len(), 32);
        assert_eq!(t2.len(), 32);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t1, t2);
        assert!(constant_time_eq(t1.as_bytes(), t1.as_bytes()));
        assert!(!constant_time_eq(t1.as_bytes(), t2.as_bytes()));
        assert!(!constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    #[test]
    fn decodes_percent_encoding_utf8_and_queries() {
        assert_eq!(
            percent_decode("%D0%A0%D0%B0%D0%B1%D0%BE%D1%82%D0%B0", false),
            "Работа"
        );
        assert_eq!(percent_decode("My+Profile%201", false), "My+Profile 1");
        assert_eq!(percent_decode("Desk+Gate", true), "Desk Gate");
        let q = parse_query("device=Desk+Gate&fit=contain");
        assert_eq!(q.get("device").map(String::as_str), Some("Desk Gate"));
        assert_eq!(q.get("fit").map(String::as_str), Some("contain"));
    }

    #[test]
    fn decodes_chunked_body_and_handles_incomplete() {
        assert_eq!(try_decode_chunked(b"5\r\nhello").unwrap(), None);
        let decoded = try_decode_chunked(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n")
            .unwrap()
            .unwrap();
        assert_eq!(decoded, b"hello world");
    }

    #[test]
    fn parses_multipart_form_data() {
        let ct = "multipart/form-data; boundary=----TestBoundary";
        let body = b"------TestBoundary\r\n\
Content-Disposition: form-data; name=\"fit\"\r\n\r\n\
contain\r\n\
------TestBoundary\r\n\
Content-Disposition: form-data; name=\"file\"; filename=\"pic.png\"\r\n\
Content-Type: image/png\r\n\r\n\
\x89PNG\r\n\x1a\n\r\n\
------TestBoundary--\r\n";
        let parts = parse_multipart(body, ct).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "fit");
        assert_eq!(parts[0].data, b"contain");
        assert_eq!(parts[1].name, "file");
        assert_eq!(parts[1].filename.as_deref(), Some("pic.png"));
        assert_eq!(parts[1].content_type.as_deref(), Some("image/png"));
        assert_eq!(parts[1].data, b"\x89PNG\r\n\x1a\n");
    }

    #[tokio::test]
    async fn api_endpoints_end_to_end() {
        let tg = ok_device_server().await;
        let astro = ok_device_server().await;
        let tg_host = crate::divoom_api::tests::host(&tg);
        let astro_host = crate::divoom_api::tests::host(&astro);
        let rpc_calls = Arc::new(StdMutex::new(Vec::new()));
        let (addr, tx, handle) =
            spawn_test_server(test_context(tg_host.clone(), astro_host.clone()), mock_rpc(rpc_calls.clone(), Ok(json!({"done": true})))).await;
        let base = format!("http://{}", addr);
        let client = reqwest::Client::new();

        // 1. Auth checks
        let r = client.get(format!("{}/status", base)).send().await.unwrap();
        assert_eq!(r.status(), 401);
        assert_eq!(r.headers().get("www-authenticate").unwrap(), "Bearer");

        let r = client
            .get(format!("{}/status", base))
            .header("Authorization", "Bearer wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401);

        let r = client
            .get(format!("{}/status", base))
            .header("Authorization", format!("Bearer {}", TEST_TOKEN))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let status_json: Value = r.json().await.unwrap();
        assert_eq!(status_json["ok"], true);
        assert_eq!(status_json["devices"].as_array().unwrap().len(), 2);

        let r = client
            .get(format!("{}/devices", base))
            .header("X-Api-Key", TEST_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .get(format!("{}/profiles", base))
            .header("X-Api-Key", TEST_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.json::<Value>().await.unwrap()["profiles"].as_array().unwrap().len(), 2);

        // 2. Brightness & power (Times Gate + AstroToo + validation)
        let r = client
            .post(format!("{}/brightness", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "brightness": 55 }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/brightness", base))
            .header("X-Api-Key", TEST_TOKEN)
            .body("77")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/brightness", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "brightness": 101 }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{}/brightness?device=Astro+Cube", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "brightness": 40 }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert!(astro
            .received_requests()
            .await
            .unwrap()
            .iter()
            .any(|req| req.url.path() == "/divoom_api"));

        let r = client
            .post(format!("{}/power", base))
            .header("X-Api-Key", TEST_TOKEN)
            .body("off")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/power?device={}", base, astro_host))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "on": true }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        // 3. Screen image (raw, multipart, JSON base64, JSON URL, animated GIF, validation)
        let png = png_bytes(32, 32, [255, 0, 128]);
        let r = client
            .post(format!("{}/screen/0/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .body(png.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{}/screen/6/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .body(png.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{}/screen/2/image?device=Astro+Cube", base))
            .header("X-Api-Key", TEST_TOKEN)
            .body(png.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{}/screen/2/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .header("Content-Type", "image/png")
            .body(png.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.json::<Value>().await.unwrap()["screen"], 2);

        let b64 = format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(&png));
        let r = client
            .post(format!("{}/screen/3/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "image": b64, "fit": "contain" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let img_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/pic.png"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png.clone()))
            .mount(&img_server)
            .await;
        let r = client
            .post(format!("{}/screen/4/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "url": format!("{}/pic.png", img_server.uri()) }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let gif = make_test_gif(&[[255, 0, 0, 255], [0, 255, 0, 255]], 80);
        let r = client
            .post(format!("{}/screen/5/image", base))
            .header("X-Api-Key", TEST_TOKEN)
            .header("Content-Type", "image/gif")
            .body(gif)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let anim_json: Value = r.json().await.unwrap();
        assert_eq!(anim_json["frames"], 2);

        // Multipart upload with raw TCP + Expect: 100-continue
        let boundary = "ApiTestBound";
        let mut mp = Vec::new();
        mp.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"t.png\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        mp.extend_from_slice(&png);
        mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let req_head = format!(
            "POST /screen/1/image HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Api-Key: {TEST_TOKEN}\r\nExpect: 100-continue\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\n\r\n",
            mp.len()
        );
        stream.write_all(req_head.as_bytes()).await.unwrap();
        let mut cont = [0u8; 64];
        let n = stream.read(&mut cont).await.unwrap();
        assert!(std::str::from_utf8(&cont[..n]).unwrap().contains("100 Continue"));
        stream.write_all(&mp).await.unwrap();
        let mut resp_bytes = Vec::new();
        stream.read_to_end(&mut resp_bytes).await.unwrap();
        assert!(String::from_utf8_lossy(&resp_bytes).starts_with("HTTP/1.1 200 OK"));

        // 4. Screen text
        let r = client
            .post(format!("{}/screen/1/text", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "text": "   " }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{}/screen/1/text", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "text": "CI OK", "background": "#003300" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/screen/2/text", base))
            .header("X-Api-Key", TEST_TOKEN)
            .header("Content-Type", "text/plain")
            .body("DEPLOYED")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        // 5. Profiles (ASCII path, Cyrillic percent-encoded path, JSON body, 404)
        let r = client
            .post(format!("{}/profile/Work", base))
            .header("X-Api-Key", TEST_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/profile/%D0%A0%D0%B0%D0%B1%D0%BE%D1%82%D0%B0", base))
            .header("X-Api-Key", TEST_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.json::<Value>().await.unwrap()["profile"], "Работа");

        let r = client
            .post(format!("{}/profile", base))
            .header("X-Api-Key", TEST_TOKEN)
            .json(&json!({ "name": "work" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let r = client
            .post(format!("{}/profile/Missing", base))
            .header("X-Api-Key", TEST_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404);

        let recorded = rpc_calls.lock().unwrap().clone();
        assert_eq!(recorded.len(), 5);
        assert_eq!(recorded[0].0, "screen_text");
        assert_eq!(recorded[0].1["screen_index"], 0);
        assert_eq!(recorded[1].0, "screen_text");
        assert_eq!(recorded[1].1["screen_index"], 1);
        assert_eq!(recorded[1].1["text"], "DEPLOYED");
        assert_eq!(recorded[2].0, "apply_profile");
        assert_eq!(recorded[2].1["profile_id"], "p-work");
        assert_eq!(recorded[3].0, "apply_profile");
        assert_eq!(recorded[3].1["profile_id"], "p-ru");
        assert_eq!(recorded[4].0, "apply_profile");
        assert_eq!(recorded[4].1["profile_id"], "p-work");

        // 6. Clean shutdown & rebind on the exact same port
        let _ = tx.send(true);
        handle.await.unwrap();
        let rebound = TcpListener::bind(addr).await;
        assert!(rebound.is_ok(), "port should be freed immediately after shutdown");
    }

    #[tokio::test]
    async fn rejects_oversized_content_length_with_413() {
        let (addr, tx, handle) = spawn_test_server(
            test_context("127.0.0.1:9".into(), "127.0.0.1:9".into()),
            mock_rpc(Arc::new(StdMutex::new(Vec::new())), Ok(Value::Null)),
        )
        .await;

        let mut stream = TcpStream::connect(addr).await.unwrap();
        let huge = format!(
            "POST /screen/1/image HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Api-Key: {TEST_TOKEN}\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY_BYTES + 1
        );
        stream.write_all(huge.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.unwrap();
        assert!(String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 413"));

        let _ = tx.send(true);
        handle.await.unwrap();
    }
}
