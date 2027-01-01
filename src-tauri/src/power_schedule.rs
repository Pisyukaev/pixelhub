//! Brightness schedule and screens off while the PC is away (#39).
//!
//! Each device can have a day and a night brightness, optionally screens off
//! at night, and optionally screens off while the PC is locked, asleep or its
//! display is off. The frontend keeps the settings (`power_schedule_<ip>`) and
//! pushes them here with `set_power_schedule`; one tokio task applies them,
//! so it keeps working while the webview is hidden or gone.
//!
//! The schedule only acts on a change of what it wants (a new period, the PC
//! locked or back): a brightness the user sets by hand stays until the next
//! change. New settings (and the app start) apply everything they control at
//! once. A send that fails is retried on the next tick.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;
use std::time::Duration;

use chrono::Timelike;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use crate::divoom_api::send_command;
use crate::divoom_protocol as proto;

/// How often the schedule is checked (and failed sends retried).
const TICK: Duration = Duration::from_secs(15);
const MINUTES_PER_DAY: u16 = 24 * 60;

/// Settings of one device, as the frontend keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PowerSchedule {
    /// Day and night brightness by time.
    pub schedule_enabled: bool,
    /// Minutes since local midnight.
    pub day_start: u16,
    /// 0..=100
    pub day_brightness: u8,
    /// Minutes since local midnight.
    pub night_start: u16,
    /// 0..=100; not used with `night_off`.
    pub night_brightness: u8,
    /// Screens off at night instead of the night brightness.
    pub night_off: bool,
    /// Screens off while the PC is locked, asleep or its display is off.
    pub off_when_idle: bool,
}

/// What the schedule wants on the device now; `None` = not its business.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    screen_on: Option<bool>,
    brightness: Option<u8>,
}

fn is_night(s: &PowerSchedule, minute: u16) -> bool {
    let night = s.night_start % MINUTES_PER_DAY;
    let day = s.day_start % MINUTES_PER_DAY;
    if night == day {
        return false;
    }
    if night < day {
        minute >= night && minute < day
    } else {
        minute >= night || minute < day
    }
}

fn target(s: &PowerSchedule, minute: u16, pc_idle: bool) -> Target {
    let night = s.schedule_enabled && is_night(s, minute);
    let night_off = night && s.night_off;
    // With screens off at night the day brightness stays, so the morning
    // starts at it.
    let brightness = s
        .schedule_enabled
        .then(|| (if night && !s.night_off { s.night_brightness } else { s.day_brightness }).min(100));
    let controls_power = s.off_when_idle || (s.schedule_enabled && s.night_off);
    let screen_on = controls_power.then(|| !(night_off || (s.off_when_idle && pc_idle)));
    Target { screen_on, brightness }
}

#[derive(Debug, Default)]
struct Device {
    schedule: Option<PowerSchedule>,
    is_astrotoo: bool,
    device_id: Option<u64>,
    /// What the device last took from here; `None` = send it.
    sent_brightness: Option<u8>,
    sent_screen_on: Option<bool>,
    last_error: Option<String>,
}

static DEVICES: LazyLock<Mutex<HashMap<String, Device>>> = LazyLock::new(Default::default);
static WAKE: LazyLock<Notify> = LazyLock::new(Notify::new);

// Why the PC counts as away; any of them is enough.
static LOCKED: AtomicBool = AtomicBool::new(false);
static DISPLAY_OFF: AtomicBool = AtomicBool::new(false);
static SUSPENDED: AtomicBool = AtomicBool::new(false);

fn pc_idle() -> bool {
    LOCKED.load(Ordering::Relaxed) || DISPLAY_OFF.load(Ordering::Relaxed) || SUSPENDED.load(Ordering::Relaxed)
}

fn local_minute() -> u16 {
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

async fn send_screen_on(ip: &str, is_astrotoo: bool, device_id: Option<u64>, on: bool) -> Result<(), String> {
    if is_astrotoo {
        crate::astrotoo_commands::set_astrotoo_screen_on(ip, device_id, on).await
    } else {
        send_command(ip, &proto::on_off_screen(&u8::from(on).into())).await.map(|_| ())
    }
}

async fn send_brightness(ip: &str, is_astrotoo: bool, device_id: Option<u64>, brightness: u8) -> Result<(), String> {
    if is_astrotoo {
        crate::astrotoo_commands::set_astrotoo_brightness(ip, device_id, brightness).await
    } else {
        send_command(ip, &proto::set_brightness(&brightness.into())).await.map(|_| ())
    }
}

/// Sends what changed since the last send.
///
/// Verified on a real Times Gate: `Channel/SetBrightness` wakes the screens
/// even when they were turned off with `Channel/OnOffScreen: 0` (and leaves
/// the ambient light off even after a later `OnOffScreen: 1`). So power goes
/// first, and brightness is skipped while the screens are meant to stay off.
async fn apply_device(ip: &str, device: &mut Device, minute: u16, pc_idle: bool) {
    let Some(schedule) = &device.schedule else { return };
    let want = target(schedule, minute, pc_idle);
    let mut error = None;

    match want.screen_on {
        Some(on) if device.sent_screen_on != Some(on) => {
            match send_screen_on(ip, device.is_astrotoo, device.device_id, on).await {
                Ok(_) => device.sent_screen_on = Some(on),
                Err(e) => error = Some(e),
            }
        }
        Some(_) => {}
        None => {
            // If we previously turned the screens off (e.g. night_off was just
            // turned off), turn them back on before sending brightness so the
            // ambient light comes back too.
            if device.sent_screen_on == Some(false) {
                match send_screen_on(ip, device.is_astrotoo, device.device_id, true).await {
                    Ok(_) => device.sent_screen_on = None,
                    Err(e) => error = Some(e),
                }
            } else {
                device.sent_screen_on = None;
            }
        }
    }
    if want.screen_on != Some(false) {
        match want.brightness {
            Some(b) if device.sent_brightness != Some(b) => {
                match send_brightness(ip, device.is_astrotoo, device.device_id, b).await {
                    Ok(_) => device.sent_brightness = Some(b),
                    Err(e) => error = Some(e),
                }
            }
            Some(_) => {}
            None => device.sent_brightness = None,
        }
    }

    if error != device.last_error {
        match &error {
            Some(e) => eprintln!("[Power schedule] {}: {}; retrying", ip, e),
            None => eprintln!("[Power schedule] {}: applied", ip),
        }
        device.last_error = error;
    }
}

async fn apply_all() {
    let (minute, idle) = (local_minute(), pc_idle());
    let mut devices = DEVICES.lock().await;
    for (ip, device) in devices.iter_mut() {
        apply_device(ip, device, minute, idle).await;
    }
}

/// The schedule loop; runs for the life of the app.
pub async fn run() {
    loop {
        apply_all().await;
        tokio::select! {
            _ = tokio::time::sleep(TICK) => {}
            _ = WAKE.notified() => {}
        }
    }
}

/// Sets (or with `None` removes) the schedule of the device at `ip_address`
/// and applies it at once. The same settings again change nothing.
#[tauri::command]
pub async fn set_power_schedule(
    ip_address: String,
    schedule: Option<PowerSchedule>,
    device_type: Option<String>,
    device_id: Option<u64>,
) {
    let is_astrotoo = device_type.as_deref() == Some("AstroToo");
    let mut restore_on: Option<(bool, Option<u64>)> = None;
    {
        let mut devices = DEVICES.lock().await;
        match schedule {
            Some(schedule) => {
                let device = devices.entry(ip_address.clone()).or_default();
                let transport_changed = device.is_astrotoo != is_astrotoo;
                device.is_astrotoo = is_astrotoo;
                device.device_id = device_id;
                if device.schedule.as_ref() != Some(&schedule) || transport_changed {
                    // Keep `sent_screen_on` so we know whether we turned the screens off.
                    device.schedule = Some(schedule);
                    device.sent_brightness = None;
                    device.last_error = None;
                }
            }
            None => {
                if let Some(prev) = devices.remove(&ip_address) {
                    if prev.sent_screen_on == Some(false) {
                        restore_on = Some((prev.is_astrotoo, prev.device_id));
                    }
                }
            }
        }
    }
    if let Some((restore_is_astrotoo, restore_device_id)) = restore_on {
        let _ = send_screen_on(&ip_address, restore_is_astrotoo, restore_device_id, true).await;
    }
    WAKE.notify_one();
}

/// Records a change of the PC's state and applies it soon.
#[cfg(target_os = "windows")]
fn set_flag(flag: &AtomicBool, value: bool) {
    if flag.swap(value, Ordering::Relaxed) != value {
        WAKE.notify_one();
    }
}

/// Starts watching the PC's lock, sleep and display state (Windows only).
pub fn watch_pc_state() {
    #[cfg(target_os = "windows")]
    pc_events::start();
}

#[cfg(target_os = "windows")]
mod pc_events {
    //! A hidden window that receives the session lock/unlock, suspend/resume
    //! and display on/off notifications. It is never shown.

    use super::{apply_all, set_flag, DISPLAY_OFF, LOCKED, SUSPENDED};
    use std::time::Duration;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
    use windows_sys::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
    use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage,
        DEVICE_NOTIFY_WINDOW_HANDLE, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
        PBT_POWERSETTINGCHANGE, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_OVERLAPPED, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };

    /// Windows waits about 2 s for apps to handle a suspend.
    const SUSPEND_BUDGET: Duration = Duration::from_millis(1800);

    pub fn start() {
        let spawned = std::thread::Builder::new().name("pc-power-events".into()).spawn(|| unsafe {
            if let Err(e) = message_loop() {
                eprintln!("[Power schedule] PC state events unavailable: {}", e);
            }
        });
        if let Err(e) = spawned {
            eprintln!("[Power schedule] Failed to start the PC state watcher: {}", e);
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    // windows-sys' GUID has no PartialEq.
    fn same_guid(a: &GUID, b: &GUID) -> bool {
        (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
    }

    unsafe fn message_loop() -> Result<(), String> {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("PixelHubPowerEvents");
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&class) == 0 {
            return Err("RegisterClassW failed".into());
        }
        // A top-level window (not message-only): suspend and resume are
        // broadcast to top-level windows only.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".into());
        }
        if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
            eprintln!("[Power schedule] Lock/unlock events unavailable");
        }
        // Also sends the current display state at once.
        if RegisterPowerSettingNotification(hwnd, &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE) == 0 {
            eprintln!("[Power schedule] Display on/off events unavailable");
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_WTSSESSION_CHANGE => match wparam as u32 {
                WTS_SESSION_LOCK => set_flag(&LOCKED, true),
                WTS_SESSION_UNLOCK => set_flag(&LOCKED, false),
                _ => {}
            },
            WM_POWERBROADCAST => match wparam as u32 {
                PBT_APMSUSPEND => {
                    SUSPENDED.store(true, std::sync::atomic::Ordering::Relaxed);
                    // The network goes down with the PC: send now and wait.
                    tauri::async_runtime::block_on(async {
                        let _ = tokio::time::timeout(SUSPEND_BUDGET, apply_all()).await;
                    });
                }
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => set_flag(&SUSPENDED, false),
                PBT_POWERSETTINGCHANGE if lparam != 0 => {
                    let setting = &*(lparam as *const POWERBROADCAST_SETTING);
                    if same_guid(&setting.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE) && setting.DataLength >= 1 {
                        // 0 off, 1 on, 2 dimmed.
                        set_flag(&DISPLAY_OFF, setting.Data[0] == 0);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divoom_api::tests::host;
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const fn hm(h: u16, m: u16) -> u16 {
        h * 60 + m
    }

    fn schedule() -> PowerSchedule {
        PowerSchedule {
            schedule_enabled: true,
            day_start: hm(8, 0),
            day_brightness: 80,
            night_start: hm(22, 30),
            night_brightness: 20,
            night_off: false,
            off_when_idle: false,
        }
    }

    #[test]
    fn night_wraps_past_midnight() {
        let s = schedule();
        assert!(!is_night(&s, hm(12, 0)));
        assert!(!is_night(&s, hm(22, 29)));
        assert!(is_night(&s, hm(22, 30)));
        assert!(is_night(&s, hm(3, 0)));
        assert!(!is_night(&s, hm(8, 0)));
        // Night inside one day (e.g. a day shift sleeper).
        let day_sleeper = PowerSchedule { day_start: hm(16, 0), night_start: hm(8, 0), ..s.clone() };
        assert!(is_night(&day_sleeper, hm(12, 0)));
        assert!(!is_night(&day_sleeper, hm(20, 0)));
        // Same start for both: always day.
        let same = PowerSchedule { day_start: hm(8, 0), night_start: hm(8, 0), ..s };
        assert!(!is_night(&same, hm(8, 0)));
    }

    #[test]
    fn target_follows_the_settings() {
        let s = schedule();
        let t = |s: &PowerSchedule, m, idle| target(s, m, idle);
        assert_eq!(t(&s, hm(12, 0), false), Target { screen_on: None, brightness: Some(80) });
        assert_eq!(t(&s, hm(23, 0), true), Target { screen_on: None, brightness: Some(20) });

        let off_at_night = PowerSchedule { night_off: true, ..s.clone() };
        assert_eq!(t(&off_at_night, hm(12, 0), false), Target { screen_on: Some(true), brightness: Some(80) });
        assert_eq!(t(&off_at_night, hm(23, 0), false), Target { screen_on: Some(false), brightness: Some(80) });

        let idle_only = PowerSchedule { schedule_enabled: false, night_off: true, off_when_idle: true, ..s };
        assert_eq!(t(&idle_only, hm(23, 0), false), Target { screen_on: Some(true), brightness: None });
        assert_eq!(t(&idle_only, hm(12, 0), true), Target { screen_on: Some(false), brightness: None });
    }

    async fn device_server(error_code: i32) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/post"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": error_code })))
            .mount(&server)
            .await;
        server
    }

    async fn sent(server: &MockServer, seen: &mut usize) -> Vec<Value> {
        let requests = server.received_requests().await.unwrap();
        let new = requests[*seen..]
            .iter()
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect();
        *seen = requests.len();
        new
    }

    fn device(s: PowerSchedule) -> Device {
        Device { schedule: Some(s), ..Default::default() }
    }

    #[tokio::test]
    async fn sends_only_changes() {
        let server = device_server(0).await;
        let ip = host(&server);
        let mut seen = 0;
        let mut d = device(PowerSchedule { off_when_idle: true, ..schedule() });

        // First run: everything the schedule controls, power before brightness.
        apply_device(&ip, &mut d, hm(12, 0), false).await;
        assert_eq!(
            sent(&server, &mut seen).await,
            [
                json!({ "Command": "Channel/OnOffScreen", "OnOff": 1 }),
                json!({ "Command": "Channel/SetBrightness", "Brightness": 80 }),
            ]
        );
        // Nothing changed: nothing sent, so a brightness set by hand stays.
        apply_device(&ip, &mut d, hm(13, 0), false).await;
        assert!(sent(&server, &mut seen).await.is_empty());
        // The PC is locked -> screens off.
        apply_device(&ip, &mut d, hm(13, 0), true).await;
        assert_eq!(sent(&server, &mut seen).await, [json!({ "Command": "Channel/OnOffScreen", "OnOff": 0 })]);
        // Night comes while still locked -> do NOT send brightness (it would wake the screens).
        apply_device(&ip, &mut d, hm(23, 0), true).await;
        assert!(sent(&server, &mut seen).await.is_empty());
        // The PC is back -> turn screens on first, then apply the night brightness.
        apply_device(&ip, &mut d, hm(23, 5), false).await;
        assert_eq!(
            sent(&server, &mut seen).await,
            [
                json!({ "Command": "Channel/OnOffScreen", "OnOff": 1 }),
                json!({ "Command": "Channel/SetBrightness", "Brightness": 20 }),
            ]
        );
    }

    #[tokio::test]
    async fn retries_a_failed_send() {
        let server = device_server(1).await;
        let ip = host(&server);
        let mut seen = 0;
        let mut d = device(schedule());
        apply_device(&ip, &mut d, hm(12, 0), false).await;
        assert_eq!(sent(&server, &mut seen).await.len(), 1);
        assert!(d.last_error.is_some());

        server.reset().await;
        seen = 0;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
            .mount(&server)
            .await;
        apply_device(&ip, &mut d, hm(12, 0), false).await;
        assert_eq!(sent(&server, &mut seen).await, [json!({ "Command": "Channel/SetBrightness", "Brightness": 80 })]);
        assert!(d.last_error.is_none());
        apply_device(&ip, &mut d, hm(12, 0), false).await;
        assert!(sent(&server, &mut seen).await.is_empty());
    }

    #[tokio::test]
    async fn restores_screens_when_night_off_is_disabled() {
        let server = device_server(0).await;
        let ip = host(&server);
        let mut seen = 0;
        let mut d = device(PowerSchedule { night_off: true, ..schedule() });

        // Night starts -> screens turned off.
        apply_device(&ip, &mut d, hm(23, 0), false).await;
        assert_eq!(sent(&server, &mut seen).await, [json!({ "Command": "Channel/OnOffScreen", "OnOff": 0 })]);

        // User turns night_off off while still at night -> OnOffScreen: 1 first, then night brightness.
        d.schedule = Some(PowerSchedule { night_off: false, ..schedule() });
        d.sent_brightness = None;
        apply_device(&ip, &mut d, hm(23, 0), false).await;
        assert_eq!(
            sent(&server, &mut seen).await,
            [
                json!({ "Command": "Channel/OnOffScreen", "OnOff": 1 }),
                json!({ "Command": "Channel/SetBrightness", "Brightness": 20 }),
            ]
        );
    }

    #[tokio::test]
    async fn astrotoo_schedule_posts_to_divoom_api() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ReturnCode": 0 })))
            .mount(&server)
            .await;

        let ip = host(&server);
        let mut d = Device {
            schedule: Some(PowerSchedule { off_when_idle: true, ..schedule() }),
            is_astrotoo: true,
            device_id: Some(300493649),
            ..Default::default()
        };

        apply_device(&ip, &mut d, hm(12, 0), false).await;
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 2);
        let p0: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        let p1: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(p0["Command"], "Channel/OnOffScreen");
        assert_eq!(p0["OnOff"], 1);
        assert_eq!(p0["DeviceType"], "AstroToo");
        assert_eq!(p0["DeviceId"], 300493649);
        assert_eq!(p1["Command"], "Channel/SetBrightness");
        assert_eq!(p1["Brightness"], 80);
        assert_eq!(p1["DeviceType"], "AstroToo");
        assert_eq!(p1["DeviceId"], 300493649);
    }
}
