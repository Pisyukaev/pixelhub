mod app_settings;
mod assistant;
mod assistant_hooks;
mod astrotoo_commands;
mod astrotoo_protocol;
mod backup;
mod clock_store;
mod cs2;
mod device_commands;
mod dial_preview;
mod divoom_api;
mod divoom_protocol;
mod dota2;
mod dota2_hero;
mod gif_frames;
mod gsi;
mod image_store;
mod draw_commands;
mod live_screen;
mod local_api;
mod mcp_server;
mod media_session;
mod models;
mod pc_monitor;
mod power_schedule;
mod profile_hotkeys;
mod screen_state;
mod system_metrics;
mod tray;

use std::sync::atomic::Ordering;
use tauri::Manager;

#[cfg(debug_assertions)]
fn setup_devtools(app: &tauri::App) {
    if let Some(main_window) = app.get_webview_window("main") {
        main_window.open_devtools();
    }
}

#[cfg(not(debug_assertions))]
fn setup_devtools(_app: &tauri::App) {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    dotenvy::dotenv().ok();

    let _ = std::panic::set_hook(Box::new(|_| {
        system_metrics::stop_sidecar_service();
    }));

    tauri::Builder::default()
        .setup(|app| {
            setup_devtools(app);

            if let Some(data_dir) = app.path().app_data_dir().ok() {
                app_settings::init(data_dir);
            }

            local_api::init(app.handle().clone());
            mcp_server::init();
            system_metrics::setup_sidecar_service();
            gsi::start_all_gsi_servers();
            assistant::start_server();
            tauri::async_runtime::spawn(power_schedule::run());
            power_schedule::watch_pc_state();

            tray::setup(app)?;

            if let Some(window) = app.get_webview_window("main") {
                let window_clone = window.clone();
                let app_handle = app.handle().clone();
                let _ = window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        if app_settings::CLOSE_TO_TRAY.load(Ordering::Relaxed) {
                            api.prevent_close();
                            let _ = window_clone.hide();
                        } else {
                            system_metrics::stop_sidecar_service();
                            app_handle.exit(0);
                        }
                    }
                });

                let args: Vec<String> = std::env::args().collect();
                if args.iter().any(|a| a == "--minimized") {
                    let _ = window.hide();
                }
            }

            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .invoke_handler(tauri::generate_handler![
            device_commands::scan_devices,
            device_commands::get_device_info,
            device_commands::set_brightness,
            device_commands::set_switch_screen,
            device_commands::set_temperature_mode,
            device_commands::set_mirror_mode,
            device_commands::set_24_hours_mode,
            device_commands::reboot_device,
            device_commands::set_ambient_light,
            device_commands::set_timer,
            device_commands::set_stopwatch,
            device_commands::set_noise_status,
            device_commands::exit_tool_mode,
            device_commands::set_local_token,
            device_commands::check_device,
            draw_commands::upload_image_from_url,
            draw_commands::upload_image_from_file,
            draw_commands::upload_image_data,
            draw_commands::upload_animated_image,
            draw_commands::upload_pixoo_image_data,
            draw_commands::upload_pixoo_animated_image,
            draw_commands::fetch_image_base64,
            draw_commands::get_lcd_info,
            draw_commands::activate_pc_monitor,
            draw_commands::send_pc_metrics,
            draw_commands::select_lcd_clock,
            image_store::store_screen_image,
            image_store::store_screen_image_bytes,
            image_store::read_stored_image,
            image_store::prune_stored_images,
            backup::export_backup,
            backup::read_backup_file,
            backup::restore_backup_images,
            live_screen::send_live_screen,
            live_screen::get_live_screen_idle,
            local_api::get_local_api_status,
            local_api::update_local_api_settings,
            local_api::regenerate_local_api_token,
            local_api::sync_local_api_context,
            local_api::respond_local_api_request,
            mcp_server::get_mcp_server_status,
            mcp_server::update_mcp_server_settings,
            mcp_server::regenerate_mcp_server_token,
            media_session::get_media_session,
            screen_state::get_device_screens,
            screen_state::clear_device_screens,
            dial_preview::get_dial_previews,
            dial_preview::decode_dial_preview,
            clock_store::get_store_categories,
            clock_store::get_store_clocks,
            clock_store::get_store_clock_detail,
            clock_store::get_clock_config,
            clock_store::get_sub_clocks,
            clock_store::select_clock,
            clock_store::set_clock_config,
            clock_store::get_active_clock_id,
            gsi::get_games_status,
            gsi::get_game_setup,
            gsi::install_game_gsi_config,
            assistant::get_assistant_status,
            assistant::sync_assistant_slots,
            assistant::simulate_assistant_event,
            assistant::clear_assistant_sessions,
            assistant::encode_agent_gif,
            assistant::get_assistant_integrations,
            assistant::install_assistant_hooks,
            assistant::uninstall_assistant_hooks,
            dota2_hero::get_cached_hero_gif,
            dota2_hero::fetch_dota2_hero_video,
            dota2_hero::encode_dota2_hero_gif,
            system_metrics::get_system_metrics,
            pc_monitor::start_pc_monitor,
            pc_monitor::stop_pc_monitor,
            pc_monitor::get_pc_monitor_status,
            power_schedule::set_power_schedule,
            app_settings::set_close_to_tray,
            app_settings::get_close_to_tray,
            tray::set_tray_labels,
            tray::set_tray_profiles,
            profile_hotkeys::sync_profile_hotkeys,
            astrotoo_commands::astrotoo_get_capabilities,
            astrotoo_commands::astrotoo_get_clock_info,
            astrotoo_commands::astrotoo_get_screen_snapshot,
            astrotoo_commands::astrotoo_get_fonts,
            astrotoo_commands::astrotoo_get_device_clocks,
            astrotoo_commands::astrotoo_create_watchface,
            astrotoo_commands::astrotoo_patch_watchface,
            astrotoo_commands::astrotoo_share_watchface,
            astrotoo_commands::astrotoo_get_brightness,
            astrotoo_commands::astrotoo_set_brightness,
            astrotoo_commands::astrotoo_set_switch_screen,
            astrotoo_commands::astrotoo_set_time24_flag,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");

    system_metrics::stop_sidecar_service();
}
