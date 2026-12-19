use std::sync::Mutex;

use serde::Deserialize;
use tauri::menu::{
    CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Emitter, Manager, State, Wry};

use crate::profile_hotkeys::{ProfileSwitchEvent, PROFILE_SWITCH_EVENT};
use crate::system_metrics;

const TRAY_ID: &str = "main";
const PROFILE_ID_PREFIX: &str = "profile:";

#[derive(Debug, Clone, Deserialize)]
pub struct TrayProfileEntry {
    pub device_ip: String,
    pub device_name: String,
    pub profile_id: String,
    pub profile_name: String,
    pub active: bool,
}

/// Tray menu labels and profile items, kept so the menu can be rebuilt on
/// language changes or when screen profiles are added, edited or switched.
pub struct TrayState {
    show_label: String,
    quit_label: String,
    profiles_label: String,
    profiles: Vec<TrayProfileEntry>,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            show_label: "Показать".into(),
            quit_label: "Выход".into(),
            profiles_label: "Профили".into(),
            profiles: Vec::new(),
        }
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn build_menu(app: &AppHandle, state: &TrayState) -> tauri::Result<Menu<Wry>> {
    let mut builder = MenuBuilder::new(app);

    if !state.profiles.is_empty() {
        // Group entries by device_ip while preserving the order they arrived in.
        let mut device_order: Vec<String> = Vec::new();
        for entry in &state.profiles {
            if !device_order.iter().any(|ip| ip == &entry.device_ip) {
                device_order.push(entry.device_ip.clone());
            }
        }

        let mut profiles_submenu = SubmenuBuilder::new(app, &state.profiles_label);
        if device_order.len() == 1 {
            for (idx, entry) in state.profiles.iter().enumerate() {
                let item = CheckMenuItemBuilder::with_id(
                    format!("{PROFILE_ID_PREFIX}{idx}"),
                    &entry.profile_name,
                )
                .checked(entry.active)
                .build(app)?;
                profiles_submenu = profiles_submenu.item(&item);
            }
        } else {
            for device_ip in &device_order {
                let device_name = state
                    .profiles
                    .iter()
                    .find(|e| &e.device_ip == device_ip)
                    .map(|e| e.device_name.as_str())
                    .unwrap_or(device_ip.as_str());
                let mut dev_submenu = SubmenuBuilder::new(app, device_name);
                for (idx, entry) in state.profiles.iter().enumerate() {
                    if &entry.device_ip != device_ip {
                        continue;
                    }
                    let item = CheckMenuItemBuilder::with_id(
                        format!("{PROFILE_ID_PREFIX}{idx}"),
                        &entry.profile_name,
                    )
                    .checked(entry.active)
                    .build(app)?;
                    dev_submenu = dev_submenu.item(&item);
                }
                let built_dev = dev_submenu.build()?;
                profiles_submenu = profiles_submenu.item(&built_dev);
            }
        }

        let built_profiles = profiles_submenu.build()?;
        let sep = PredefinedMenuItem::separator(app)?;
        builder = builder.item(&built_profiles).item(&sep);
    }

    let show = MenuItemBuilder::with_id("show", &state.show_label).build(app)?;
    let quit = MenuItemBuilder::with_id("quit", &state.quit_label).build(app)?;
    builder.items(&[&show, &quit]).build()
}

fn rebuild_tray_menu(app: &AppHandle, state: &TrayState) -> Result<(), String> {
    let menu = build_menu(app, state).map_err(|e| e.to_string())?;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Builds the tray icon. The labels are Russian (the i18n fallback) until the
/// webview sends them in the chosen language with `set_tray_labels`.
pub fn setup(app: &App) -> tauri::Result<()> {
    let initial = TrayState::default();
    let menu = build_menu(app.handle(), &initial)?;
    app.manage(Mutex::new(initial));

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("PixelHub")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "show" => show_main_window(app),
                "quit" => {
                    crate::bt_transport::disconnect_all();
                    system_metrics::stop_sidecar_service();
                    app.exit(0);
                }
                _ => {
                    if let Some(rest) = id.strip_prefix(PROFILE_ID_PREFIX) {
                        if let Ok(idx) = rest.parse::<usize>() {
                            let target = app
                                .try_state::<Mutex<TrayState>>()
                                .and_then(|s| s.lock().ok().and_then(|g| g.profiles.get(idx).cloned()));
                            if let Some(entry) = target {
                                let _ = app.emit(
                                    PROFILE_SWITCH_EVENT,
                                    ProfileSwitchEvent {
                                        device_ip: entry.device_ip,
                                        profile_id: entry.profile_id,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

#[tauri::command]
pub fn set_tray_labels(
    app: AppHandle,
    state: State<'_, Mutex<TrayState>>,
    show: String,
    quit: String,
    profiles: Option<String>,
) -> Result<(), String> {
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    guard.show_label = show;
    guard.quit_label = quit;
    if let Some(profiles_label) = profiles {
        guard.profiles_label = profiles_label;
    }
    rebuild_tray_menu(&app, &guard)
}

#[tauri::command]
pub fn set_tray_profiles(
    app: AppHandle,
    state: State<'_, Mutex<TrayState>>,
    profiles: Vec<TrayProfileEntry>,
) -> Result<(), String> {
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    guard.profiles = profiles;
    rebuild_tray_menu(&app, &guard)
}
