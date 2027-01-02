use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

pub const DEFAULT_LOCAL_API_PORT: u16 = 47635;
pub const DEFAULT_MCP_PORT: u16 = 47636;

pub static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(true);
static SETTINGS_PATH: OnceLock<PathBuf> = OnceLock::new();
static SETTINGS: LazyLock<Mutex<PersistedSettings>> =
    LazyLock::new(|| Mutex::new(PersistedSettings::default()));

fn default_close_to_tray() -> bool {
    true
}

fn default_local_api_port() -> u16 {
    DEFAULT_LOCAL_API_PORT
}

fn default_mcp_port() -> u16 {
    DEFAULT_MCP_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalApiSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_local_api_port")]
    pub port: u16,
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub default_device_ip: Option<String>,
}

impl Default for LocalApiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_LOCAL_API_PORT,
            allow_lan: false,
            token: String::new(),
            default_device_ip: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpServerSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub port: u16,
    #[serde(default)]
    pub token: String,
}

impl Default for McpServerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_MCP_PORT,
            token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PersistedSettings {
    #[serde(default = "default_close_to_tray")]
    close_to_tray: bool,
    #[serde(default)]
    local_api: LocalApiSettings,
    #[serde(default)]
    mcp_server: McpServerSettings,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            local_api: LocalApiSettings::default(),
            mcp_server: McpServerSettings::default(),
        }
    }
}

fn lock_settings() -> std::sync::MutexGuard<'static, PersistedSettings> {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init(app_data_dir: PathBuf) {
    let path = app_data_dir.join("settings.json");

    if let Ok(data) = fs::read_to_string(&path) {
        if let Ok(settings) = serde_json::from_str::<PersistedSettings>(&data) {
            CLOSE_TO_TRAY.store(settings.close_to_tray, Ordering::Relaxed);
            *lock_settings() = settings;
        }
    }

    SETTINGS_PATH.set(path).ok();
}

fn persist(settings: &PersistedSettings) {
    let Some(path) = SETTINGS_PATH.get() else {
        return;
    };

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(settings).unwrap_or_default(),
    );
}

pub fn get_local_api_settings() -> LocalApiSettings {
    lock_settings().local_api.clone()
}

pub fn save_local_api_settings(settings: LocalApiSettings) {
    let snapshot = {
        let mut guard = lock_settings();
        guard.local_api = settings;
        guard.clone()
    };
    persist(&snapshot);
}

pub fn get_mcp_server_settings() -> McpServerSettings {
    lock_settings().mcp_server.clone()
}

pub fn save_mcp_server_settings(settings: McpServerSettings) {
    let snapshot = {
        let mut guard = lock_settings();
        guard.mcp_server = settings;
        guard.clone()
    };
    persist(&snapshot);
}

#[tauri::command]
pub fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::Relaxed);
    let snapshot = {
        let mut guard = lock_settings();
        guard.close_to_tray = enabled;
        guard.clone()
    };
    persist(&snapshot);
}

#[tauri::command]
pub fn get_close_to_tray() -> bool {
    CLOSE_TO_TRAY.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_legacy_settings_without_local_api() {
        let parsed: PersistedSettings = serde_json::from_str(r#"{"close_to_tray": false}"#).unwrap();
        assert!(!parsed.close_to_tray);
        assert_eq!(parsed.local_api, LocalApiSettings::default());
        assert!(!parsed.local_api.enabled);
        assert!(!parsed.local_api.allow_lan);
        assert_eq!(parsed.local_api.port, DEFAULT_LOCAL_API_PORT);
        assert_eq!(parsed.local_api.token, "");
        assert_eq!(parsed.local_api.default_device_ip, None);
        assert_eq!(parsed.mcp_server, McpServerSettings::default());
        assert!(!parsed.mcp_server.enabled);
        assert_eq!(parsed.mcp_server.port, DEFAULT_MCP_PORT);
        assert_eq!(parsed.mcp_server.token, "");
    }

    #[test]
    fn round_trips_local_api_settings() {
        let original = PersistedSettings {
            close_to_tray: true,
            local_api: LocalApiSettings {
                enabled: true,
                port: 48000,
                allow_lan: true,
                token: "0123456789abcdef0123456789abcdef".into(),
                default_device_ip: Some("192.168.1.42".into()),
            },
            mcp_server: McpServerSettings {
                enabled: true,
                port: 48001,
                token: "fedcba9876543210fedcba9876543210".into(),
            },
        };
        let json = serde_json::to_string_pretty(&original).unwrap();
        let decoded: PersistedSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, original);
    }
}
