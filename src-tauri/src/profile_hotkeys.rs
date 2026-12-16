//! Global hotkeys for switching screen profiles (#40).
//!
//! The frontend keeps the per-device profiles (`screen_profiles_<ip>`) and
//! pushes all configured hotkeys here with `sync_profile_hotkeys`. When a
//! hotkey is pressed, Rust emits the `profile-switch` event to the webview so
//! it can render and send the profile's screens even while hidden in the tray.

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// Event name emitted to the webview when a profile is triggered from a hotkey
/// or from the tray menu.
pub const PROFILE_SWITCH_EVENT: &str = "profile-switch";

#[derive(Debug, Clone, Serialize)]
pub struct ProfileSwitchEvent {
    pub device_ip: String,
    pub profile_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfileHotkeyBinding {
    pub device_ip: String,
    pub profile_id: String,
    pub shortcut: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HotkeyRegistrationError {
    pub device_ip: String,
    pub profile_id: String,
    pub shortcut: String,
    pub error: String,
}

/// Replaces all registered profile hotkeys with `bindings`.
///
/// Shortcuts that fail to parse or cannot be registered (for example, because
/// another program already owns them) are reported in the returned list while
/// the remaining valid bindings are still registered.
#[tauri::command]
pub fn sync_profile_hotkeys(
    app: AppHandle,
    bindings: Vec<ProfileHotkeyBinding>,
) -> Result<Vec<HotkeyRegistrationError>, String> {
    let gs = app.global_shortcut();
    gs.unregister_all().map_err(|e| e.to_string())?;

    let mut errors = Vec::new();

    for binding in bindings {
        let trimmed = binding.shortcut.trim();
        if trimmed.is_empty() {
            continue;
        }

        let shortcut = match Shortcut::from_str(trimmed) {
            Ok(s) => s,
            Err(err) => {
                errors.push(HotkeyRegistrationError {
                    device_ip: binding.device_ip,
                    profile_id: binding.profile_id,
                    shortcut: binding.shortcut,
                    error: err.to_string(),
                });
                continue;
            }
        };

        let device_ip = binding.device_ip.clone();
        let profile_id = binding.profile_id.clone();

        if let Err(err) = gs.on_shortcut(shortcut, move |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                let _ = app.emit(
                    PROFILE_SWITCH_EVENT,
                    ProfileSwitchEvent {
                        device_ip: device_ip.clone(),
                        profile_id: profile_id.clone(),
                    },
                );
            }
        }) {
            errors.push(HotkeyRegistrationError {
                device_ip: binding.device_ip,
                profile_id: binding.profile_id,
                shortcut: binding.shortcut,
                error: err.to_string(),
            });
        }
    }

    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_recorded_hotkey_formats() {
        for combo in [
            "Ctrl+Alt+1",
            "Ctrl+Shift+F1",
            "Alt+Super+A",
            "Ctrl+Alt+Numpad1",
            "Ctrl+Alt+Up",
            "F12",
        ] {
            assert!(
                Shortcut::from_str(combo).is_ok(),
                "expected `{combo}` to parse as a global shortcut"
            );
        }
        assert!(Shortcut::from_str("NotAKey+???").is_err());
    }
}
