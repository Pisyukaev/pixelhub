//! Windows SMTC ("Now playing") media session reader and live placeholders.
//!
//! Reads the active media session via WinRT
//! `GlobalSystemMediaTransportControlsSessionManager`, covering Spotify,
//! browsers (YouTube, web players), Windows Media Player, VLC, etc.
//!
//! All WinRT calls run on a single dedicated OS thread so the session manager
//! COM proxy stays on one thread and never blocks Tokio. Polling is throttled
//! and cover thumbnails are resized/JPEG-encoded and cached by track key.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const POLL_MIN_INTERVAL: Duration = Duration::from_millis(400);
#[cfg(any(target_os = "windows", test))]
const THUMB_RETRY_INTERVAL: Duration = Duration::from_secs(1);
#[cfg(any(target_os = "windows", test))]
const MAX_THUMB_ATTEMPTS: u8 = 3;
#[cfg(target_os = "windows")]
const MAX_THUMB_BYTES: u64 = 4 * 1024 * 1024;
#[cfg(target_os = "windows")]
const MAX_COVER_DIM: u32 = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaPlaybackStatus {
    Playing,
    Paused,
    Stopped,
    Changing,
    #[default]
    None,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaSessionInfo {
    pub supported: bool,
    pub active: bool,
    pub status: MediaPlaybackStatus,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_name: String,
    pub app_id: String,
    pub cover_hash: Option<String>,
    pub thumbnail: Option<String>,
    pub thumbnail_unchanged: bool,
}

#[derive(Debug, Clone, Default)]
struct MediaSnapshot {
    info: MediaSessionInfo,
    track_key: (String, String, String, String),
    thumb_attempts: u8,
    last_thumb_attempt: Option<Instant>,
    last_poll: Option<Instant>,
}

fn state() -> &'static Mutex<MediaSnapshot> {
    static STATE: OnceLock<Mutex<MediaSnapshot>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(MediaSnapshot {
            info: MediaSessionInfo {
                supported: cfg!(target_os = "windows"),
                ..Default::default()
            },
            ..Default::default()
        })
    })
}

fn lock_state() -> MutexGuard<'static, MediaSnapshot> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// Live screen placeholders
// ---------------------------------------------------------------------------

pub const MEDIA_PLACEHOLDER_KEYS: [&str; 5] = [
    "media_title",
    "media_artist",
    "media_album",
    "media_status",
    "media_app",
];

pub fn is_media_placeholder(key: &str) -> bool {
    MEDIA_PLACEHOLDER_KEYS.contains(&key)
}

pub fn status_label(status: MediaPlaybackStatus) -> Option<&'static str> {
    match status {
        MediaPlaybackStatus::Playing | MediaPlaybackStatus::Changing => Some("PLAYING"),
        MediaPlaybackStatus::Paused => Some("PAUSED"),
        MediaPlaybackStatus::Stopped => Some("STOPPED"),
        MediaPlaybackStatus::None => None,
    }
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Reads cached media metadata without blocking on WinRT.
/// Returns `None` for unknown keys, `Some(None)` when inactive or empty.
pub fn placeholder_value(key: &str) -> Option<Option<String>> {
    if !is_media_placeholder(key) {
        return None;
    }
    let guard = lock_state();
    let info = &guard.info;
    if !info.active {
        return Some(None);
    }
    Some(match key {
        "media_title" => non_empty(&info.title),
        "media_artist" => non_empty(&info.artist),
        "media_album" => non_empty(&info.album),
        "media_status" => status_label(info.status).map(str::to_string),
        "media_app" => non_empty(&info.app_name),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}

pub fn friendly_app_name(aumid: &str) -> String {
    let raw = aumid.trim();
    if raw.is_empty() {
        return String::new();
    }
    let lower = raw.to_ascii_lowercase();
    let known: &[(&str, &str)] = &[
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("microsoftedge", "Edge"),
        ("firefox", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("yandex", "Yandex Music"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("zunemusic", "Media Player"),
        ("windows.media", "Media Player"),
        ("vlc", "VLC"),
        ("foobar2000", "foobar2000"),
        ("aimp", "AIMP"),
        ("tidal", "TIDAL"),
        ("deezer", "Deezer"),
        ("soundcloud", "SoundCloud"),
        ("telegram", "Telegram"),
        ("discord", "Discord"),
        ("mpv", "mpv"),
        ("potplayer", "PotPlayer"),
    ];
    for (needle, name) in known {
        if lower.contains(needle) {
            return (*name).to_string();
        }
    }
    // Strip UWP package family suffix (`Vendor.App_hash!Entry`).
    let base = raw.split('!').next().unwrap_or(raw);
    let base = base.split('_').next().unwrap_or(base);
    // Take last path/namespace segment and drop `.exe`.
    let segment = base
        .rsplit(|c| c == '\\' || c == '/' || c == '.')
        .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe"))
        .unwrap_or(base);
    segment
        .strip_suffix(".exe")
        .or_else(|| segment.strip_suffix(".EXE"))
        .unwrap_or(segment)
        .to_string()
}

#[cfg(target_os = "windows")]
fn encode_cover_jpeg(raw: &[u8]) -> Result<(String, String), String> {
    use base64::{engine::general_purpose, Engine as _};
    use image::codecs::jpeg::JpegEncoder;
    use image::imageops::FilterType;

    let img = image::load_from_memory(raw).map_err(|e| format!("decode cover: {}", e))?;
    let resized = if img.width() > MAX_COVER_DIM || img.height() > MAX_COVER_DIM {
        img.resize(MAX_COVER_DIM, MAX_COVER_DIM, FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut jpeg = Vec::with_capacity(16 * 1024);
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ColorType::Rgb8,
        )
        .map_err(|e| format!("encode cover jpeg: {}", e))?;
    let hash = fnv1a_hex(&jpeg);
    let data_url = format!(
        "data:image/jpeg;base64,{}",
        general_purpose::STANDARD.encode(&jpeg)
    );
    Ok((data_url, hash))
}

// ---------------------------------------------------------------------------
// Windows SMTC worker thread
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win_smtc {
    use std::sync::mpsc;

    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as SmtcSession,
        GlobalSystemMediaTransportControlsSessionManager as SmtcManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as SmtcStatus,
    };
    use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

    use super::*;

    type Reply = Result<MediaSnapshot, String>;
    type Request = mpsc::Sender<Reply>;

    fn worker_sender() -> &'static Mutex<Option<mpsc::Sender<Request>>> {
        static SENDER: OnceLock<Mutex<Option<mpsc::Sender<Request>>>> = OnceLock::new();
        SENDER.get_or_init(|| Mutex::new(None))
    }

    fn spawn_worker() -> Result<mpsc::Sender<Request>, String> {
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("media-session".into())
            .spawn(move || {
                let mut manager: Option<SmtcManager> = None;
                let mut prev = MediaSnapshot {
                    info: MediaSessionInfo {
                        supported: true,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                while let Ok(reply_tx) = rx.recv() {
                    let result = read_windows_media(&mut manager, &prev);
                    if let Ok(ref snapshot) = result {
                        prev = snapshot.clone();
                    }
                    let _ = reply_tx.send(result);
                }
            })
            .map_err(|e| format!("Failed to spawn media session thread: {}", e))?;
        Ok(tx)
    }

    pub fn poll_blocking() -> Result<MediaSnapshot, String> {
        let req_tx = {
            let mut guard = worker_sender().lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                *guard = Some(spawn_worker()?);
            }
            guard.as_ref().unwrap().clone()
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        if req_tx.send(reply_tx).is_err() {
            // Worker died unexpectedly; respawn once.
            let fresh = spawn_worker()?;
            let mut guard = worker_sender().lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(fresh.clone());
            let (tx2, rx2) = mpsc::channel();
            fresh
                .send(tx2)
                .map_err(|_| "Media session worker unavailable".to_string())?;
            return rx2
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| format!("Media session poll timed out: {}", e))?;
        }
        reply_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|e| format!("Media session poll timed out: {}", e))?
    }

    fn map_status(status: SmtcStatus) -> MediaPlaybackStatus {
        match status {
            SmtcStatus::Playing => MediaPlaybackStatus::Playing,
            SmtcStatus::Paused => MediaPlaybackStatus::Paused,
            SmtcStatus::Stopped => MediaPlaybackStatus::Stopped,
            SmtcStatus::Changing => MediaPlaybackStatus::Changing,
            SmtcStatus::Opened => MediaPlaybackStatus::Stopped,
            _ => MediaPlaybackStatus::None,
        }
    }

    struct Candidate {
        app_id: String,
        title: String,
        artist: String,
        album: String,
        status: MediaPlaybackStatus,
        thumbnail: Option<IRandomAccessStreamReference>,
        is_current: bool,
    }

    impl Candidate {
        fn has_metadata(&self) -> bool {
            !self.title.trim().is_empty() || !self.artist.trim().is_empty()
        }

        fn is_playing(&self) -> bool {
            matches!(
                self.status,
                MediaPlaybackStatus::Playing | MediaPlaybackStatus::Changing
            )
        }
    }

    fn read_candidate(session: &SmtcSession, is_current: bool) -> Option<Candidate> {
        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
        let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
        let album = props.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
        let status = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .map(map_status)
            .unwrap_or(MediaPlaybackStatus::None);
        let app_id = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let thumbnail = props.Thumbnail().ok();
        Some(Candidate {
            app_id,
            title,
            artist,
            album,
            status,
            thumbnail,
            is_current,
        })
    }

    fn read_thumbnail_bytes(thumb_ref: &IRandomAccessStreamReference) -> Result<Vec<u8>, String> {
        let stream = thumb_ref
            .OpenReadAsync()
            .map_err(|e| format!("OpenReadAsync: {}", e))?
            .get()
            .map_err(|e| format!("OpenReadAsync.get: {}", e))?;
        let size = stream.Size().map_err(|e| format!("stream.Size: {}", e))?;
        if size == 0 || size > MAX_THUMB_BYTES {
            return Err(format!("Thumbnail size out of bounds: {}", size));
        }
        let reader = DataReader::CreateDataReader(&stream)
            .map_err(|e| format!("CreateDataReader: {}", e))?;
        reader
            .LoadAsync(size as u32)
            .map_err(|e| format!("LoadAsync: {}", e))?
            .get()
            .map_err(|e| format!("LoadAsync.get: {}", e))?;
        let available = reader
            .UnconsumedBufferLength()
            .map_err(|e| format!("UnconsumedBufferLength: {}", e))? as usize;
        if available == 0 {
            return Err("Thumbnail buffer is empty".to_string());
        }
        let mut raw = vec![0u8; available];
        reader
            .ReadBytes(&mut raw)
            .map_err(|e| format!("ReadBytes: {}", e))?;
        Ok(raw)
    }

    fn read_sessions(manager: &SmtcManager) -> windows::core::Result<Vec<Candidate>> {
        let mut candidates = Vec::new();
        let current_app = manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| {
                let app = s.SourceAppUserModelId().ok().map(|id| id.to_string());
                if let Some(c) = read_candidate(&s, true) {
                    candidates.push(c);
                }
                app
            });
        let sessions = manager.GetSessions()?;
        let count = sessions.Size()?;
        for i in 0..count {
            if let Ok(s) = sessions.GetAt(i) {
                let app = s.SourceAppUserModelId().ok().map(|id| id.to_string());
                if current_app.is_some()
                    && app == current_app
                    && candidates.iter().any(|c| c.is_current)
                {
                    continue;
                }
                if let Some(c) = read_candidate(&s, false) {
                    candidates.push(c);
                }
            }
        }
        Ok(candidates)
    }

    fn pick_best(mut candidates: Vec<Candidate>) -> Option<Candidate> {
        candidates.retain(|c| c.has_metadata());
        if let Some(pos) = candidates.iter().position(|c| c.is_current && c.is_playing()) {
            return Some(candidates.swap_remove(pos));
        }
        if let Some(pos) = candidates.iter().position(|c| c.is_playing()) {
            return Some(candidates.swap_remove(pos));
        }
        if let Some(pos) = candidates.iter().position(|c| c.is_current) {
            return Some(candidates.swap_remove(pos));
        }
        candidates.into_iter().next()
    }

    fn read_windows_media(
        manager_opt: &mut Option<SmtcManager>,
        prev: &MediaSnapshot,
    ) -> Result<MediaSnapshot, String> {
        let mut retried = false;
        let candidates = loop {
            if manager_opt.is_none() {
                let mgr = SmtcManager::RequestAsync()
                    .map_err(|e| format!("SMTC RequestAsync: {}", e))?
                    .get()
                    .map_err(|e| format!("SMTC RequestAsync.get: {}", e))?;
                *manager_opt = Some(mgr);
            }
            match read_sessions(manager_opt.as_ref().unwrap()) {
                Ok(list) => break list,
                Err(e) if !retried => {
                    retried = true;
                    *manager_opt = None;
                    let _ = e;
                }
                Err(e) => return Err(format!("SMTC read failed: {}", e)),
            }
        };

        let now = Instant::now();
        let Some(best) = pick_best(candidates) else {
            return Ok(MediaSnapshot {
                info: MediaSessionInfo {
                    supported: true,
                    active: false,
                    status: MediaPlaybackStatus::None,
                    ..Default::default()
                },
                track_key: Default::default(),
                thumb_attempts: 0,
                last_thumb_attempt: None,
                last_poll: Some(now),
            });
        };

        let track_key = (
            best.app_id.clone(),
            best.title.clone(),
            best.artist.clone(),
            best.album.clone(),
        );
        let same_track = track_key == prev.track_key;
        let mut thumbnail = if same_track {
            prev.info.thumbnail.clone()
        } else {
            None
        };
        let mut cover_hash = if same_track {
            prev.info.cover_hash.clone()
        } else {
            None
        };
        let mut thumb_attempts = if same_track { prev.thumb_attempts } else { 0 };
        let mut last_thumb_attempt = if same_track {
            prev.last_thumb_attempt
        } else {
            None
        };

        let should_retry_thumb = thumbnail.is_none()
            && thumb_attempts < MAX_THUMB_ATTEMPTS
            && last_thumb_attempt
                .map(|at| at.elapsed() >= THUMB_RETRY_INTERVAL)
                .unwrap_or(true);

        if should_retry_thumb {
            thumb_attempts = thumb_attempts.saturating_add(1);
            last_thumb_attempt = Some(now);
            if let Some(thumb_ref) = best.thumbnail.as_ref() {
                if let Ok(raw) = read_thumbnail_bytes(thumb_ref) {
                    if let Ok((data_url, hash)) = encode_cover_jpeg(&raw) {
                        thumbnail = Some(data_url);
                        cover_hash = Some(hash);
                    }
                }
            }
        }

        let app_name = friendly_app_name(&best.app_id);
        Ok(MediaSnapshot {
            info: MediaSessionInfo {
                supported: true,
                active: true,
                status: best.status,
                title: best.title,
                artist: best.artist,
                album: best.album,
                app_name,
                app_id: best.app_id,
                cover_hash,
                thumbnail,
                thumbnail_unchanged: false,
            },
            track_key,
            thumb_attempts,
            last_thumb_attempt,
            last_poll: Some(now),
        })
    }
}

#[cfg(not(target_os = "windows"))]
mod win_smtc {
    use super::*;

    pub fn poll_blocking() -> Result<MediaSnapshot, String> {
        Ok(MediaSnapshot {
            info: MediaSessionInfo {
                supported: false,
                active: false,
                status: MediaPlaybackStatus::None,
                ..Default::default()
            },
            last_poll: Some(Instant::now()),
            ..Default::default()
        })
    }
}

fn current_snapshot_blocking() -> Result<MediaSessionInfo, String> {
    {
        let guard = lock_state();
        if let Some(at) = guard.last_poll {
            if at.elapsed() < POLL_MIN_INTERVAL {
                return Ok(guard.info.clone());
            }
        }
    }
    let snapshot = win_smtc::poll_blocking()?;
    let info = snapshot.info.clone();
    *lock_state() = snapshot;
    Ok(info)
}

#[tauri::command]
pub async fn get_media_session(
    known_cover_hash: Option<String>,
) -> Result<MediaSessionInfo, String> {
    let mut info = tokio::task::spawn_blocking(current_snapshot_blocking)
        .await
        .map_err(|e| format!("Failed to read media session: {}", e))??;
    if known_cover_hash.is_some() && known_cover_hash == info.cover_hash {
        info.thumbnail = None;
        info.thumbnail_unchanged = true;
    }
    Ok(info)
}

#[cfg(test)]
pub(crate) fn set_test_snapshot(info: MediaSessionInfo) {
    let track_key = (
        info.app_id.clone(),
        info.title.clone(),
        info.artist.clone(),
        info.album.clone(),
    );
    *lock_state() = MediaSnapshot {
        info,
        track_key,
        thumb_attempts: 0,
        last_thumb_attempt: None,
        last_poll: Some(Instant::now()),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_friendly_app_names() {
        assert_eq!(friendly_app_name("Spotify.exe"), "Spotify");
        assert_eq!(
            friendly_app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        assert_eq!(friendly_app_name("chrome.exe"), "Chrome");
        assert_eq!(friendly_app_name("MSEdge"), "Edge");
        assert_eq!(
            friendly_app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "Media Player"
        );
        assert_eq!(friendly_app_name("com.yandex.music"), "Yandex Music");
        assert_eq!(friendly_app_name("vlc.exe"), "VLC");
        assert_eq!(friendly_app_name("CustomPlayer.exe"), "CustomPlayer");
        assert_eq!(friendly_app_name(""), "");
    }

    #[test]
    fn fnv1a_hash_is_stable_and_hex() {
        assert_eq!(fnv1a_hex(b""), "cbf29ce484222325");
        assert_eq!(fnv1a_hex(b"hello").len(), 16);
        assert_ne!(fnv1a_hex(b"a"), fnv1a_hex(b"b"));
    }

    #[test]
    fn maps_status_labels() {
        assert_eq!(status_label(MediaPlaybackStatus::Playing), Some("PLAYING"));
        assert_eq!(status_label(MediaPlaybackStatus::Changing), Some("PLAYING"));
        assert_eq!(status_label(MediaPlaybackStatus::Paused), Some("PAUSED"));
        assert_eq!(status_label(MediaPlaybackStatus::Stopped), Some("STOPPED"));
        assert_eq!(status_label(MediaPlaybackStatus::None), None);
    }

    #[test]
    fn placeholder_values_follow_cached_state() {
        assert!(is_media_placeholder("media_title"));
        assert!(is_media_placeholder("media_artist"));
        assert!(is_media_placeholder("media_album"));
        assert!(is_media_placeholder("media_status"));
        assert!(is_media_placeholder("media_app"));
        assert!(!is_media_placeholder("cpu"));
        assert_eq!(placeholder_value("unknown"), None);

        set_test_snapshot(MediaSessionInfo {
            supported: true,
            active: true,
            status: MediaPlaybackStatus::Playing,
            title: "Get Lucky".into(),
            artist: "Daft Punk".into(),
            album: "RAM".into(),
            app_name: "Spotify".into(),
            app_id: "Spotify.exe".into(),
            ..Default::default()
        });
        assert_eq!(
            placeholder_value("media_title"),
            Some(Some("Get Lucky".into()))
        );
        assert_eq!(
            placeholder_value("media_artist"),
            Some(Some("Daft Punk".into()))
        );
        assert_eq!(placeholder_value("media_album"), Some(Some("RAM".into())));
        assert_eq!(
            placeholder_value("media_status"),
            Some(Some("PLAYING".into()))
        );
        assert_eq!(placeholder_value("media_app"), Some(Some("Spotify".into())));

        set_test_snapshot(MediaSessionInfo {
            supported: true,
            active: false,
            status: MediaPlaybackStatus::None,
            ..Default::default()
        });
        assert_eq!(placeholder_value("media_title"), Some(None));
        assert_eq!(placeholder_value("media_status"), Some(None));
    }

    /// Manual check: reads the live Windows SMTC session.
    /// cargo test --manifest-path src-tauri/Cargo.toml smtc_read_live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn smtc_read_live() {
        let info = win_smtc::poll_blocking().expect("poll_blocking failed").info;
        println!(
            "supported={} active={} status={:?} app='{}' ({}) title='{}' artist='{}' album='{}' cover_hash={:?} thumb_len={:?}",
            info.supported,
            info.active,
            info.status,
            info.app_name,
            info.app_id,
            info.title,
            info.artist,
            info.album,
            info.cover_hash,
            info.thumbnail.as_ref().map(|t| t.len())
        );
        assert!(info.supported);
    }

    /// Manual check on a real Times Gate via webcam.
    /// Sends a 128×128 Now Playing live screen (cover art + scrim + status pill
    /// + live texts) to screen 4 (or `DIVOOM_TEST_SCREEN`).
    ///
    /// Modes via `DIVOOM_MEDIA_MODE`:
    /// - `ascii` (default): sends ASCII track with live texts, waits for
    ///   capture, then switches status to PAUSED without re-sending image.
    /// - `cyrillic`: renders a Cyrillic title/artist sample directly into the
    ///   background image and uses live `{media_status}`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn now_playing_on_device() {
        use base64::{engine::general_purpose, Engine as _};

        dotenvy::dotenv().ok();
        let ip = match std::env::var("DIVOOM_TEST_IP").or_else(|_| std::env::var("DIVOOM_IP")) {
            Ok(ip) if !ip.trim().is_empty() => ip.trim().to_string(),
            _ => {
                let devices = crate::device_commands::scan_devices()
                    .await
                    .expect("scan_devices failed");
                println!("Discovered devices: {:?}", devices);
                devices
                    .into_iter()
                    .find(|d| d.device_type == "Times Gate")
                    .and_then(|d| d.ip_address)
                    .expect("No Times Gate found; set DIVOOM_TEST_IP")
            }
        };
        let token = std::env::var("DIVOOM_LOCAL_TOKEN")
            .ok()
            .and_then(|t| t.trim().parse().ok());
        crate::divoom_api::set_local_token(&ip, token);

        let screen: u32 = std::env::var("DIVOOM_TEST_SCREEN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4);
        let mode = std::env::var("DIVOOM_MEDIA_MODE").unwrap_or_else(|_| "ascii".into());
        let phase_secs: u64 = std::env::var("DIVOOM_PHASE_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10);

        println!("Target Times Gate: {} screen={} mode={}", ip, screen, mode);

        let bg_file = std::env::var("DIVOOM_BG_FILE").ok().filter(|s| !s.trim().is_empty());
        let bg_b64 = if let Some(ref path) = bg_file {
            let bytes = std::fs::read(path.trim())
                .unwrap_or_else(|e| panic!("Failed to read DIVOOM_BG_FILE '{}': {}", path, e));
            println!("Loaded DIVOOM_BG_FILE={} ({} bytes)", path, bytes.len());
            general_purpose::STANDARD.encode(bytes)
        } else {
            // Create a rich album-cover test image (synthwave sunset gradient + disc + scrim + pill).
            let mut img = image::RgbaImage::new(128, 128);
            for y in 0..128u32 {
                for x in 0..128u32 {
                    let t = y as f32 / 127.0;
                    let dx = x as f32 - 64.0;
                    let dy = y as f32 - 44.0;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let mut r = (24.0 + 180.0 * t * 0.65) as f32;
                    let mut g = (18.0 + 60.0 * (1.0 - t) + (x as f32 / 128.0) * 40.0) as f32;
                    let mut b = (78.0 + 140.0 * (1.0 - t * 0.5)) as f32;
                    if dist < 24.0 && y < 60 {
                        // glowing sun disc
                        let s = 1.0 - (y as f32 - 20.0) / 40.0;
                        r = 255.0;
                        g = 110.0 + 110.0 * s.clamp(0.0, 1.0);
                        b = 70.0 + 60.0 * s.clamp(0.0, 1.0);
                        if y > 40 && (y % 4 == 0) {
                            r *= 0.35;
                            g *= 0.2;
                            b *= 0.4;
                        }
                    }
                    // Dark bottom scrim (y = 52..128)
                    if y >= 52 {
                        let a = if y < 86 {
                            ((y - 52) as f32 / 34.0) * 0.85
                        } else {
                            0.85 + ((y - 86) as f32 / 42.0) * 0.11
                        };
                        r = r * (1.0 - a) + 7.0 * a;
                        g = g * (1.0 - a) + 9.0 * a;
                        b = b * (1.0 - a) + 13.0 * a;
                    }
                    // Top-left status pill (4..68, 4..20)
                    if (4..68).contains(&x) && (4..20).contains(&y) {
                        let a = 0.72;
                        r = r * (1.0 - a) + 7.0 * a;
                        g = g * (1.0 - a) + 9.0 * a;
                        b = b * (1.0 - a) + 13.0 * a;
                    }
                    img.put_pixel(x, y, image::Rgba([r as u8, g as u8, b as u8, 255]));
                }
            }

            let mut png = Vec::new();
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageOutputFormat::Png)
                .unwrap();
            general_purpose::STANDARD.encode(png)
        };

        let (title, artist) = if mode == "cyrillic" {
            ("Привет мир", "Тест")
        } else {
            ("Get Lucky", "Daft Punk")
        };

        set_test_snapshot(MediaSessionInfo {
            supported: true,
            active: true,
            status: MediaPlaybackStatus::Playing,
            title: title.into(),
            artist: artist.into(),
            album: "RAM".into(),
            app_name: "Spotify".into(),
            app_id: "Spotify.exe".into(),
            ..Default::default()
        });

        let texts = if bg_file.is_some() {
            vec![crate::live_screen::LiveText {
                id: 1,
                template: "{media_status}".into(),
                x: 8,
                y: 6,
                width: 120,
                font: 4,
                color: "#A7F3D0".into(),
                align: 1,
            }]
        } else {
            vec![
                crate::live_screen::LiveText {
                    id: 1,
                    template: "{media_status}".into(),
                    x: 8,
                    y: 6,
                    width: 120,
                    font: 4,
                    color: "#A7F3D0".into(),
                    align: 1,
                },
                crate::live_screen::LiveText {
                    id: 2,
                    template: "{media_title}".into(),
                    x: 6,
                    y: 86,
                    width: 122,
                    font: 4,
                    color: "#FFFFFF".into(),
                    align: 1,
                },
                crate::live_screen::LiveText {
                    id: 3,
                    template: "{media_artist}".into(),
                    x: 6,
                    y: 106,
                    width: 122,
                    font: 4,
                    color: "#B8C4D9".into(),
                    align: 1,
                },
            ]
        };

        crate::live_screen::send_live_screen(ip.clone(), screen, bg_b64, texts, None)
            .await
            .expect("send_live_screen failed");
        println!("PHASE=PLAYING sent; serving for {}s", phase_secs);
        tokio::time::sleep(Duration::from_secs(phase_secs)).await;

        // Switch ONLY cached state to Paused — NO image re-send.
        set_test_snapshot(MediaSessionInfo {
            supported: true,
            active: true,
            status: MediaPlaybackStatus::Paused,
            title: title.into(),
            artist: artist.into(),
            album: "RAM".into(),
            app_name: "Spotify".into(),
            app_id: "Spotify.exe".into(),
            ..Default::default()
        });
        println!("PHASE=PAUSED updated (no image resend); serving for {}s", phase_secs);
        tokio::time::sleep(Duration::from_secs(phase_secs)).await;
    }
}
