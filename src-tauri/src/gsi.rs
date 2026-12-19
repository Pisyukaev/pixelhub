//! Shared Valve Game State Integration (GSI) infrastructure.
//!
//! Dota 2 and Counter-Strike 2 both POST JSON game state updates to an endpoint
//! configured in a `gamestate_integration_*.cfg` file inside the game's Steam
//! folder. This module owns the reusable pieces: HTTP listener state store,
//! Steam library discovery, config installation, placeholder routing, and
//! common formatting helpers.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Games send a heartbeat every `heartbeat` seconds of the config (10) even
/// when nothing changes; after this long without one the game is considered closed.
pub const STALE_AFTER: Duration = Duration::from_secs(35);
/// Number of `|` glyphs in Times Gate font 4 that span the 116 px bar track.
pub const BAR_SEGMENTS: usize = 57;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 512 * 1024;

// ---------------------------------------------------------------------------
// Store & HTTP listener
// ---------------------------------------------------------------------------

struct GsiInner<T> {
    server_error: Option<String>,
    listening: bool,
    last_update: Option<Instant>,
    game: T,
}

/// Thread-safe state store for one game's GSI HTTP listener.
pub struct GsiStore<T> {
    inner: Mutex<Option<GsiInner<T>>>,
}

impl<T: Default + Send> GsiStore<T> {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<GsiInner<T>>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with_inner<R>(&self, f: impl FnOnce(&mut GsiInner<T>) -> R) -> R {
        let mut guard = self.lock();
        let inner = guard.get_or_insert_with(|| GsiInner {
            server_error: None,
            listening: false,
            last_update: None,
            game: T::default(),
        });
        f(inner)
    }

    /// The latest game state, or `None` if the game has been silent too long.
    pub fn current_game(&self) -> Option<T>
    where
        T: Clone,
    {
        self.with_inner(|inner| match inner.last_update {
            Some(at) if at.elapsed() < STALE_AFTER => Some(inner.game.clone()),
            _ => None,
        })
    }

    pub fn server_info(&self) -> (bool, Option<String>) {
        self.with_inner(|inner| (inner.listening, inner.server_error.clone()))
    }

    /// Starts the GSI server on `127.0.0.1:<port>`. Only this PC can reach it.
    pub async fn start_server<F>(&'static self, port: u16, parser: F)
    where
        F: Fn(&Value, Option<&T>, Instant) -> T + Send + Sync + Copy + 'static,
    {
        match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => self.serve(listener, parser).await,
            Err(e) => {
                self.with_inner(|inner| {
                    inner.server_error = Some(format!("Port {} is not available: {}", port, e));
                });
            }
        }
    }

    pub async fn serve<F>(&'static self, listener: TcpListener, parser: F)
    where
        F: Fn(&Value, Option<&T>, Instant) -> T + Send + Sync + Copy + 'static,
    {
        self.with_inner(|inner| {
            inner.listening = true;
        });
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tauri::async_runtime::spawn(async move {
                        let _ = self.handle(stream, parser).await;
                    });
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }

    async fn handle<F>(&self, mut stream: TcpStream, parser: F) -> std::io::Result<()>
    where
        F: Fn(&Value, Option<&T>, Instant) -> T,
    {
        let body = match tokio::time::timeout(REQUEST_TIMEOUT, read_post_body(&mut stream)).await {
            Ok(Ok(Some(body))) => body,
            _ => {
                stream
                    .write_all(
                        b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await?;
                return stream.shutdown().await;
            }
        };
        if let Ok(payload) = serde_json::from_slice::<Value>(&body) {
            let now = Instant::now();
            self.with_inner(|inner| {
                let prev = match inner.last_update {
                    Some(at) if at.elapsed() < STALE_AFTER => Some(&inner.game),
                    _ => None,
                };
                let game = parser(&payload, prev, now);
                inner.last_update = Some(now);
                inner.game = game;
            });
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        stream.shutdown().await
    }
}

/// Body of a `POST` with `Content-Length`; `None` for anything else.
async fn read_post_body(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
    let mut data = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if data.len() > MAX_HEADER_BYTES {
            return Ok(None);
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..n]);
    };
    let Some(length) = parse_post_headers(&String::from_utf8_lossy(&data[..header_end])) else {
        return Ok(None);
    };
    if length > MAX_BODY_BYTES {
        return Ok(None);
    }
    while data.len() < header_end + length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&chunk[..n]);
    }
    Ok(Some(data[header_end..header_end + length].to_vec()))
}

/// `Content-Length` of a `POST` request head.
fn parse_post_headers(head: &str) -> Option<usize> {
    let mut lines = head.lines();
    if !lines.next()?.starts_with("POST ") {
        return None;
    }
    lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse().ok())
            .flatten()
    })
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

pub fn progress_bar(current: u32, max: u32, width: usize) -> String {
    if max == 0 || current == 0 || width == 0 {
        return " ".to_string();
    }
    let ratio = (current.min(max) as f64) / (max as f64);
    let filled = ((ratio * width as f64).round() as usize).clamp(1, width);
    "|".repeat(filled)
}

pub fn format_clock(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let s = seconds.unsigned_abs();
    format!("{}{}:{:02}", sign, s / 60, s % 60)
}

// ---------------------------------------------------------------------------
// Steam discovery & config installation
// ---------------------------------------------------------------------------

pub struct GameInstallSpec {
    pub game_dir: &'static str,
    pub marker_rel: &'static [&'static str],
    pub config_rel: &'static [&'static str],
    pub port: u16,
    pub config_body: fn(u16) -> String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameSetup {
    pub path: Option<String>,
    pub config_installed: bool,
}

fn join_rel(base: &Path, parts: &[&str]) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in parts {
        path.push(part);
    }
    path
}

pub fn config_path(root: &Path, spec: &GameInstallSpec) -> PathBuf {
    join_rel(root, spec.config_rel)
}

/// Accepts the game's root folder or one inside it (e.g. `game/dota` or `game/csgo`).
pub fn normalize_game_path(path: &Path, spec: &GameInstallSpec) -> Option<PathBuf> {
    path.ancestors()
        .find(|p| join_rel(p, spec.marker_rel).is_dir())
        .map(Path::to_path_buf)
}

pub fn find_game_path(spec: &GameInstallSpec) -> Option<PathBuf> {
    steam_libraries()
        .into_iter()
        .map(|lib| lib.join("steamapps").join("common").join(spec.game_dir))
        .find(|p| join_rel(p, spec.marker_rel).is_dir())
}

pub fn get_setup(spec: &GameInstallSpec) -> GameSetup {
    let path = find_game_path(spec);
    let config_installed = path
        .as_deref()
        .map(|p| config_path(p, spec).exists())
        .unwrap_or(false);
    GameSetup {
        path: path.map(|p| p.to_string_lossy().into_owned()),
        config_installed,
    }
}

pub fn install_config(
    spec: &GameInstallSpec,
    custom_path: Option<String>,
    game_label: &str,
) -> Result<String, String> {
    let root = match custom_path {
        Some(p) => normalize_game_path(Path::new(&p), spec)
            .ok_or_else(|| format!("Not a {} folder: {}", game_label, p))?,
        None => find_game_path(spec).ok_or_else(|| format!("{} was not found", game_label))?,
    };
    let file = config_path(&root, spec);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    }
    std::fs::write(&file, (spec.config_body)(spec.port))
        .map_err(|e| format!("Failed to write {}: {}", file.display(), e))?;
    Ok(file.to_string_lossy().into_owned())
}

/// Steam's own folder first, then the libraries listed in its `libraryfolders.vdf`.
fn steam_libraries() -> Vec<PathBuf> {
    let mut roots = steam_roots();
    let mut libraries = Vec::new();
    for root in &roots {
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            libraries.extend(library_paths_from_vdf(&vdf).into_iter().map(PathBuf::from));
        }
    }
    roots.append(&mut libraries);
    let mut unique: Vec<PathBuf> = Vec::new();
    for path in roots {
        if path.is_dir() && !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

fn library_paths_from_vdf(vdf: &str) -> Vec<String> {
    vdf.lines()
        .filter_map(|line| {
            let line = line.trim();
            if !line.starts_with("\"path\"") {
                return None;
            }
            line.split('"').nth(3).map(|p| p.replace("\\\\", "\\"))
        })
        .collect()
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = steam_path_from_registry() {
            roots.push(path);
        }
        roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            roots.push(home.join(".steam").join("steam"));
            roots.push(home.join(".local").join("share").join("Steam"));
            roots.push(
                home.join("Library")
                    .join("Application Support")
                    .join("Steam"),
            );
        }
    }
    roots
}

#[cfg(target_os = "windows")]
fn steam_path_from_registry() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let output = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    // "    SteamPath    REG_SZ    c:/program files (x86)/steam"
    let line = text.lines().find(|l| l.contains("SteamPath"))?;
    let value = line.split("REG_SZ").nth(1)?.trim();
    (!value.is_empty()).then(|| PathBuf::from(value.replace('/', "\\")))
}

// ---------------------------------------------------------------------------
// Dispatch & Tauri commands
// ---------------------------------------------------------------------------

pub fn is_game_placeholder(key: &str) -> bool {
    key.starts_with("dota_") || key.starts_with("cs2_")
}

/// For `live_screen.rs`: `None` if `key` is not a game placeholder,
/// `Some(None)` when there is no active game data.
pub fn placeholder_value(key: &str) -> Option<Option<String>> {
    if key.starts_with("dota_") {
        return crate::dota2::placeholder_value(key);
    }
    if key.starts_with("cs2_") {
        return crate::cs2::placeholder_value(key);
    }
    None
}

pub fn start_all_gsi_servers() {
    tauri::async_runtime::spawn(crate::dota2::start_gsi_server());
    tauri::async_runtime::spawn(crate::cs2::start_gsi_server());
}

#[derive(Debug, Clone, Serialize)]
pub struct GamesStatus {
    pub dota2: crate::dota2::Dota2Status,
    pub cs2: crate::cs2::Cs2Status,
}

#[tauri::command]
pub fn get_games_status() -> GamesStatus {
    GamesStatus {
        dota2: crate::dota2::status(),
        cs2: crate::cs2::status(),
    }
}

#[tauri::command]
pub fn get_game_setup(game: String) -> Result<GameSetup, String> {
    match game.as_str() {
        "dota2" => Ok(get_setup(&crate::dota2::INSTALL_SPEC)),
        "cs2" => Ok(get_setup(&crate::cs2::INSTALL_SPEC)),
        other => Err(format!("Unknown game: {}", other)),
    }
}

#[tauri::command]
pub fn install_game_gsi_config(game: String, game_path: Option<String>) -> Result<String, String> {
    match game.as_str() {
        "dota2" => install_config(&crate::dota2::INSTALL_SPEC, game_path, "Dota 2"),
        "cs2" => install_config(&crate::cs2::INSTALL_SPEC, game_path, "Counter-Strike 2"),
        other => Err(format!("Unknown game: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_content_length_of_posts_only() {
        assert_eq!(
            parse_post_headers("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\ncontent-length: 42\r\n\r\n"),
            Some(42)
        );
        assert_eq!(
            parse_post_headers("GET / HTTP/1.1\r\nContent-Length: 4\r\n\r\n"),
            None
        );
        assert_eq!(parse_post_headers("POST / HTTP/1.1\r\n\r\n"), None);
    }

    #[test]
    fn reads_steam_libraries() {
        let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}"#;
        assert_eq!(
            library_paths_from_vdf(vdf),
            vec![r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]
        );
    }

    #[test]
    fn progress_bar_scales_and_clamps() {
        assert_eq!(progress_bar(0, 100, 57), " ");
        assert_eq!(progress_bar(50, 0, 57), " ");
        assert_eq!(progress_bar(1, 1000, 57), "|");
        assert_eq!(progress_bar(50, 100, 57).len(), 29);
        assert_eq!(progress_bar(100, 100, 57).len(), 57);
        assert_eq!(progress_bar(200, 100, 57).len(), 57);
    }

    #[test]
    fn formats_clocks() {
        assert_eq!(format_clock(-75), "-1:15");
        assert_eq!(format_clock(5), "0:05");
        assert_eq!(format_clock(754), "12:34");
    }

    #[test]
    fn installs_config_into_temp_folder() {
        let dir = std::env::temp_dir().join(format!(
            "pixelhub-gsi-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let marker = dir.join("game").join("csgo");
        std::fs::create_dir_all(&marker).unwrap();

        let written = install_config(&crate::cs2::INSTALL_SPEC, Some(marker.to_string_lossy().into_owned()), "Counter-Strike 2")
            .unwrap();
        let written_path = PathBuf::from(&written);
        assert!(written_path.exists());
        assert_eq!(
            written_path,
            dir.join("game").join("csgo").join("cfg").join("gamestate_integration_divoom_monitor.cfg")
        );
        let contents = std::fs::read_to_string(&written_path).unwrap();
        assert!(contents.contains("http://127.0.0.1:47632/"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
