//! Cross-platform Bluetooth Classic (RFCOMM/SPP) transport for Divoom devices.
//!
//! Each device accepts only one RFCOMM connection at a time, and opening one
//! is slow, so `BtManager` keeps one persistent stream per normalized MAC
//! address. Platform backends implement [`BtBackend`] and [`BtStream`]:
//! - Windows: Win32 Bluetooth device discovery + Winsock `AF_BTH` RFCOMM socket.
//! - Non-Windows: compilable stub until a `bluer` (Linux) / macOS backend is added.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::divoom_bt::{normalize_bt_address, to_hex_truncated};

/// Delay after opening a new RFCOMM link before sending the first command.
/// Pixoo Max silently drops a command written immediately after connecting.
const CONNECT_SETTLE_DELAY: Duration = Duration::from_millis(500);
const DIAGNOSTIC_HEX_MAX_BYTES: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtPairedDevice {
    pub name: String,
    pub address: String,
    pub is_connected: bool,
    pub is_divoom: bool,
    pub guessed_model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtDiagnostic {
    pub platform_supported: bool,
    pub connected: bool,
    pub address: String,
    pub last_error: Option<String>,
    pub last_tx_hex: Option<String>,
    pub last_rx_hex: Option<String>,
    pub connect_channel: Option<String>,
}

/// An open RFCOMM stream to a single Bluetooth device.
pub trait BtStream: Send {
    fn write_all(&mut self, data: &[u8]) -> Result<(), String>;
    fn read_available(&mut self, initial_wait: Duration) -> Result<Vec<u8>, String>;
}

/// Platform-specific Bluetooth Classic discovery and RFCOMM connection factory.
pub trait BtBackend: Send + Sync {
    fn is_supported(&self) -> bool;
    fn list_paired_devices(&self) -> Result<Vec<BtPairedDevice>, String>;
    /// Returns `(stream, channel_label)` where `channel_label` describes how
    /// the connection succeeded (e.g. `"SPP (SDP)"` or `"RFCOMM ch 1"`).
    fn connect_rfcomm(&self, address: &str) -> Result<(Box<dyn BtStream>, String), String>;
}

struct ActiveConnection {
    stream: Box<dyn BtStream>,
    channel_label: String,
}

#[derive(Default, Clone)]
struct DiagnosticRecord {
    last_error: Option<String>,
    last_tx_hex: Option<String>,
    last_rx_hex: Option<String>,
    connect_channel: Option<String>,
}

struct DeviceSlot {
    conn: Option<ActiveConnection>,
    diag: DiagnosticRecord,
}

impl Default for DeviceSlot {
    fn default() -> Self {
        Self {
            conn: None,
            diag: DiagnosticRecord::default(),
        }
    }
}

pub struct BtManager {
    backend: Box<dyn BtBackend>,
    settle_delay: Duration,
    slots: Mutex<HashMap<String, Arc<Mutex<DeviceSlot>>>>,
}

impl BtManager {
    pub fn new(backend: Box<dyn BtBackend>, settle_delay: Duration) -> Self {
        Self {
            backend,
            settle_delay,
            slots: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_supported(&self) -> bool {
        self.backend.is_supported()
    }

    pub fn list_paired_devices(&self) -> Result<Vec<BtPairedDevice>, String> {
        self.backend.list_paired_devices()
    }

    fn slot(&self, address: &str) -> Arc<Mutex<DeviceSlot>> {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots
            .entry(address.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(DeviceSlot::default())))
            .clone()
    }

    fn ensure_connected(&self, address: &str, slot: &mut DeviceSlot) -> Result<String, String> {
        if let Some(ref conn) = slot.conn {
            return Ok(conn.channel_label.clone());
        }

        match self.backend.connect_rfcomm(address) {
            Ok((stream, channel_label)) => {
                if !self.settle_delay.is_zero() {
                    std::thread::sleep(self.settle_delay);
                }
                slot.diag.connect_channel = Some(channel_label.clone());
                slot.diag.last_error = None;
                slot.conn = Some(ActiveConnection {
                    stream,
                    channel_label: channel_label.clone(),
                });
                Ok(channel_label)
            }
            Err(err) => {
                slot.diag.last_error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn connect(&self, address: &str) -> Result<String, String> {
        let normalized = normalize_bt_address(address)?;
        let slot_arc = self.slot(&normalized);
        let mut slot = slot_arc.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_connected(&normalized, &mut slot)
    }

    pub fn send_frame(
        &self,
        address: &str,
        frame: &[u8],
        read_wait: Duration,
    ) -> Result<Vec<u8>, String> {
        let normalized = normalize_bt_address(address)?;
        let slot_arc = self.slot(&normalized);
        let mut slot = slot_arc.lock().unwrap_or_else(|e| e.into_inner());

        slot.diag.last_tx_hex = Some(to_hex_truncated(frame, DIAGNOSTIC_HEX_MAX_BYTES));

        let had_cached = slot.conn.is_some();
        self.ensure_connected(&normalized, &mut slot)?;

        let first_attempt = Self::write_and_read(&mut slot, frame, read_wait);
        match first_attempt {
            Ok(reply) => {
                slot.diag.last_rx_hex = Some(if reply.is_empty() {
                    String::new()
                } else {
                    to_hex_truncated(&reply, DIAGNOSTIC_HEX_MAX_BYTES)
                });
                slot.diag.last_error = None;
                Ok(reply)
            }
            Err(_err) if had_cached => {
                // Reconnect once if the cached RFCOMM link went stale.
                slot.conn = None;
                if let Err(conn_err) = self.ensure_connected(&normalized, &mut slot) {
                    return Err(conn_err);
                }
                match Self::write_and_read(&mut slot, frame, read_wait) {
                    Ok(reply) => {
                        slot.diag.last_rx_hex = Some(if reply.is_empty() {
                            String::new()
                        } else {
                            to_hex_truncated(&reply, DIAGNOSTIC_HEX_MAX_BYTES)
                        });
                        slot.diag.last_error = None;
                        Ok(reply)
                    }
                    Err(retry_err) => {
                        slot.conn = None;
                        slot.diag.last_error = Some(retry_err.clone());
                        Err(retry_err)
                    }
                }
            }
            Err(err) => {
                slot.conn = None;
                slot.diag.last_error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn send_frames(
        &self,
        address: &str,
        frames: &[Vec<u8>],
        per_frame_wait: Duration,
    ) -> Result<Vec<u8>, String> {
        let normalized = normalize_bt_address(address)?;
        let slot_arc = self.slot(&normalized);
        let mut slot = slot_arc.lock().unwrap_or_else(|e| e.into_inner());

        self.ensure_connected(&normalized, &mut slot)?;
        let mut last_reply = Vec::new();
        for frame in frames {
            slot.diag.last_tx_hex = Some(to_hex_truncated(frame, DIAGNOSTIC_HEX_MAX_BYTES));
            match Self::write_and_read(&mut slot, frame, per_frame_wait) {
                Ok(reply) => {
                    if !reply.is_empty() {
                        slot.diag.last_rx_hex =
                            Some(to_hex_truncated(&reply, DIAGNOSTIC_HEX_MAX_BYTES));
                    }
                    last_reply = reply;
                }
                Err(err) => {
                    slot.conn = None;
                    slot.diag.last_error = Some(err.clone());
                    return Err(err);
                }
            }
        }
        slot.diag.last_error = None;
        Ok(last_reply)
    }

    fn write_and_read(
        slot: &mut DeviceSlot,
        frame: &[u8],
        read_wait: Duration,
    ) -> Result<Vec<u8>, String> {
        let conn = slot
            .conn
            .as_mut()
            .ok_or_else(|| "Bluetooth device is not connected".to_string())?;
        conn.stream.write_all(frame)?;
        conn.stream.read_available(read_wait)
    }

    pub fn disconnect(&self, address: &str) {
        if let Ok(normalized) = normalize_bt_address(address) {
            let slot_arc = self.slot(&normalized);
            let mut slot = slot_arc.lock().unwrap_or_else(|e| e.into_inner());
            slot.conn = None;
        }
    }

    pub fn disconnect_all(&self) {
        let arcs: Vec<Arc<Mutex<DeviceSlot>>> = {
            let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            slots.values().cloned().collect()
        };
        for arc in arcs {
            let mut slot = arc.lock().unwrap_or_else(|e| e.into_inner());
            slot.conn = None;
        }
    }

    pub fn diagnostic(&self, address: &str) -> BtDiagnostic {
        let normalized = normalize_bt_address(address).unwrap_or_else(|_| address.to_string());
        let slot_arc = self.slot(&normalized);
        let slot = slot_arc.lock().unwrap_or_else(|e| e.into_inner());
        BtDiagnostic {
            platform_supported: self.backend.is_supported(),
            connected: slot.conn.is_some(),
            address: normalized,
            last_error: slot.diag.last_error.clone(),
            last_tx_hex: slot.diag.last_tx_hex.clone(),
            last_rx_hex: slot.diag.last_rx_hex.clone(),
            connect_channel: slot.diag.connect_channel.clone(),
        }
    }
}

pub fn manager() -> &'static BtManager {
    static MANAGER: OnceLock<BtManager> = OnceLock::new();
    MANAGER.get_or_init(|| BtManager::new(platform::default_backend(), CONNECT_SETTLE_DELAY))
}

pub fn disconnect_all() {
    manager().disconnect_all();
}

// ---------------------------------------------------------------------------
// Windows backend (Win32 Bluetooth + Winsock AF_BTH RFCOMM)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod platform {
    use std::collections::HashSet;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    use std::time::Duration;

    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::Bluetooth::{
        BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice, AF_BTH,
        BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BTHPROTO_RFCOMM, SOCKADDR_BTH,
    };
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NO_MORE_ITEMS, FALSE, TRUE};
    use windows_sys::Win32::Networking::WinSock::{
        closesocket, connect, recv, select, send, setsockopt, socket, WSAGetLastError, WSAStartup,
        FD_SET, INVALID_SOCKET, SOCKADDR, SOCKET, SOCKET_ERROR, SOCK_STREAM, SOL_SOCKET, SO_RCVTIMEO,
        SO_SNDTIMEO, TIMEVAL, WSADATA,
    };

    use super::{BtBackend, BtPairedDevice, BtStream};
    use crate::divoom_bt::{
        format_bt_address_u64, infer_bt_model_from_name, is_divoom_bt_name, parse_bt_address_u64,
    };

    /// Bluetooth Serial Port Profile (SPP) UUID: `00001101-0000-1000-8000-00805F9B34FB`.
    const SERIAL_PORT_UUID: GUID = GUID {
        data1: 0x0000_1101,
        data2: 0x0000,
        data3: 0x1000,
        data4: [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
    };

    fn ensure_winsock() -> Result<(), String> {
        static INIT: OnceLock<Result<(), String>> = OnceLock::new();
        INIT.get_or_init(|| unsafe {
            let mut wsa: WSADATA = zeroed();
            let rc = WSAStartup(0x0202, &mut wsa);
            if rc == 0 {
                Ok(())
            } else {
                Err(format!("WSAStartup failed with error {}", rc))
            }
        })
        .clone()
    }

    struct WindowsRfcommStream {
        sock: SOCKET,
    }

    impl Drop for WindowsRfcommStream {
        fn drop(&mut self) {
            unsafe {
                closesocket(self.sock);
            }
        }
    }

    impl WindowsRfcommStream {
        fn wait_readable(&self, timeout: Duration) -> Result<bool, String> {
            let mut readfds: FD_SET = unsafe { zeroed() };
            readfds.fd_count = 1;
            readfds.fd_array[0] = self.sock;

            let tv = TIMEVAL {
                tv_sec: timeout.as_secs() as i32,
                tv_usec: timeout.subsec_micros() as i32,
            };

            let rc = unsafe { select(0, &mut readfds, null_mut(), null_mut(), &tv) };
            if rc == SOCKET_ERROR {
                let err = unsafe { WSAGetLastError() };
                Err(format!("Bluetooth select() failed (WSA error {})", err))
            } else {
                Ok(rc > 0)
            }
        }
    }

    impl BtStream for WindowsRfcommStream {
        fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
            let mut sent_total = 0usize;
            while sent_total < data.len() {
                let chunk = &data[sent_total..];
                let rc = unsafe { send(self.sock, chunk.as_ptr(), chunk.len() as i32, 0) };
                if rc == SOCKET_ERROR {
                    let err = unsafe { WSAGetLastError() };
                    return Err(format!("Bluetooth send() failed (WSA error {})", err));
                }
                if rc == 0 {
                    return Err("Bluetooth connection closed while sending".to_string());
                }
                sent_total += rc as usize;
            }
            Ok(())
        }

        fn read_available(&mut self, initial_wait: Duration) -> Result<Vec<u8>, String> {
            const MAX_BYTES: usize = 4096;
            const DRAIN_WAIT: Duration = Duration::from_millis(80);

            let mut out = Vec::new();
            let mut buf = [0u8; 512];
            let mut wait = initial_wait;

            while out.len() < MAX_BYTES {
                if !self.wait_readable(wait)? {
                    break;
                }
                let rc = unsafe { recv(self.sock, buf.as_mut_ptr(), buf.len() as i32, 0) };
                if rc == SOCKET_ERROR {
                    let err = unsafe { WSAGetLastError() };
                    return Err(format!("Bluetooth recv() failed (WSA error {})", err));
                }
                if rc == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..rc as usize]);
                wait = DRAIN_WAIT;
            }
            Ok(out)
        }
    }

    fn open_rfcomm_socket(
        bt_addr: u64,
        service_class_id: GUID,
        port: u32,
    ) -> Result<WindowsRfcommStream, i32> {
        unsafe {
            let sock = socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32);
            if sock == INVALID_SOCKET {
                return Err(WSAGetLastError());
            }

            let snd_timeout_ms: i32 = 5000;
            setsockopt(
                sock,
                SOL_SOCKET as i32,
                SO_SNDTIMEO as i32,
                (&snd_timeout_ms as *const i32).cast(),
                size_of::<i32>() as i32,
            );
            let rcv_timeout_ms: i32 = 500;
            setsockopt(
                sock,
                SOL_SOCKET as i32,
                SO_RCVTIMEO as i32,
                (&rcv_timeout_ms as *const i32).cast(),
                size_of::<i32>() as i32,
            );

            let addr = SOCKADDR_BTH {
                addressFamily: AF_BTH,
                btAddr: bt_addr,
                serviceClassId: service_class_id,
                port,
            };

            let rc = connect(
                sock,
                (&addr as *const SOCKADDR_BTH).cast::<SOCKADDR>(),
                size_of::<SOCKADDR_BTH>() as i32,
            );
            if rc == SOCKET_ERROR {
                let err = WSAGetLastError();
                closesocket(sock);
                return Err(err);
            }

            Ok(WindowsRfcommStream { sock })
        }
    }

    fn decode_wide_name(buf: &[u16; 248]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    struct WindowsBtBackend;

    impl BtBackend for WindowsBtBackend {
        fn is_supported(&self) -> bool {
            true
        }

        fn list_paired_devices(&self) -> Result<Vec<BtPairedDevice>, String> {
            let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
                fReturnAuthenticated: TRUE,
                fReturnRemembered: TRUE,
                fReturnUnknown: FALSE,
                fReturnConnected: TRUE,
                fIssueInquiry: FALSE,
                cTimeoutMultiplier: 0,
                hRadio: null_mut(),
            };

            let mut info: BLUETOOTH_DEVICE_INFO = unsafe { zeroed() };
            info.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;

            let handle = unsafe { BluetoothFindFirstDevice(&params, &mut info) };
            if handle.is_null() {
                let err = unsafe { GetLastError() };
                if err == ERROR_NO_MORE_ITEMS {
                    return Ok(Vec::new());
                }
                return Err(format!(
                    "Bluetooth device enumeration failed (Win32 error {}). Make sure Bluetooth is enabled.",
                    err
                ));
            }

            let mut seen = HashSet::new();
            let mut devices = Vec::new();

            loop {
                let addr_u64 = unsafe { info.Address.Anonymous.ullLong };
                let address = format_bt_address_u64(addr_u64);
                if seen.insert(address.clone()) {
                    let raw_name = decode_wide_name(&info.szName);
                    let name = if raw_name.is_empty() {
                        address.clone()
                    } else {
                        raw_name
                    };
                    let is_divoom = is_divoom_bt_name(&name);
                    let guessed_model = infer_bt_model_from_name(&name).to_string();
                    devices.push(BtPairedDevice {
                        name,
                        address,
                        is_connected: info.fConnected != 0,
                        is_divoom,
                        guessed_model,
                    });
                }

                info.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
                let ok = unsafe { BluetoothFindNextDevice(handle, &mut info) };
                if ok == 0 {
                    break;
                }
            }

            unsafe {
                BluetoothFindDeviceClose(handle);
            }

            devices.sort_by(|a, b| {
                b.is_divoom
                    .cmp(&a.is_divoom)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });

            Ok(devices)
        }

        fn connect_rfcomm(&self, address: &str) -> Result<(Box<dyn BtStream>, String), String> {
            ensure_winsock()?;
            let bt_addr = parse_bt_address_u64(address)?;

            // Try SDP lookup for Serial Port Profile first, then direct RFCOMM ch 1.
            let sdp_err = match open_rfcomm_socket(bt_addr, SERIAL_PORT_UUID, 0) {
                Ok(stream) => return Ok((Box::new(stream), "SPP (SDP)".to_string())),
                Err(err) => err,
            };

            let zero_guid: GUID = unsafe { zeroed() };
            let ch1_err = match open_rfcomm_socket(bt_addr, zero_guid, 1) {
                Ok(stream) => return Ok((Box::new(stream), "RFCOMM ch 1".to_string())),
                Err(err) => err,
            };

            Err(format!(
                "Could not open RFCOMM connection to {} (SDP WSA error {}, ch 1 WSA error {}). \
Ensure the device is powered on, in range, paired as a Classic Bluetooth device (not LE only), \
and not currently connected to the Divoom phone app.",
                address, sdp_err, ch1_err
            ))
        }
    }

    pub fn default_backend() -> Box<dyn BtBackend> {
        Box::new(WindowsBtBackend)
    }
}

// ---------------------------------------------------------------------------
// Non-Windows stub (placeholder for future Linux `bluer` / macOS backend)
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{BtBackend, BtPairedDevice, BtStream};

    struct StubBtBackend;

    impl BtBackend for StubBtBackend {
        fn is_supported(&self) -> bool {
            false
        }

        fn list_paired_devices(&self) -> Result<Vec<BtPairedDevice>, String> {
            Ok(Vec::new())
        }

        fn connect_rfcomm(&self, _address: &str) -> Result<(Box<dyn BtStream>, String), String> {
            Err("Bluetooth RFCOMM is currently implemented on Windows only.".to_string())
        }
    }

    pub fn default_backend() -> Box<dyn BtBackend> {
        Box::new(StubBtBackend)
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    struct MockStream {
        fail_next_write: Arc<AtomicBool>,
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        reply: Vec<u8>,
    }

    impl BtStream for MockStream {
        fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
            if self.fail_next_write.swap(false, Ordering::SeqCst) {
                return Err("Simulated stale link".to_string());
            }
            self.writes.lock().unwrap().push(data.to_vec());
            Ok(())
        }

        fn read_available(&mut self, _initial_wait: Duration) -> Result<Vec<u8>, String> {
            Ok(self.reply.clone())
        }
    }

    struct MockBackend {
        connect_count: Arc<AtomicUsize>,
        fail_next_write: Arc<AtomicBool>,
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        reply: Vec<u8>,
    }

    impl BtBackend for MockBackend {
        fn is_supported(&self) -> bool {
            true
        }

        fn list_paired_devices(&self) -> Result<Vec<BtPairedDevice>, String> {
            Ok(vec![BtPairedDevice {
                name: "TimeBox-Evo".to_string(),
                address: "11:22:33:44:55:66".to_string(),
                is_connected: false,
                is_divoom: true,
                guessed_model: "Timebox Evo".to_string(),
            }])
        }

        fn connect_rfcomm(&self, _address: &str) -> Result<(Box<dyn BtStream>, String), String> {
            self.connect_count.fetch_add(1, Ordering::SeqCst);
            Ok((
                Box::new(MockStream {
                    fail_next_write: self.fail_next_write.clone(),
                    writes: self.writes.clone(),
                    reply: self.reply.clone(),
                }),
                "Mock SPP".to_string(),
            ))
        }
    }

    #[test]
    fn reuses_stream_and_reconnects_on_write_failure() {
        let connect_count = Arc::new(AtomicUsize::new(0));
        let fail_next_write = Arc::new(AtomicBool::new(false));
        let writes = Arc::new(Mutex::new(Vec::new()));

        let manager = BtManager::new(
            Box::new(MockBackend {
                connect_count: connect_count.clone(),
                fail_next_write: fail_next_write.clone(),
                writes: writes.clone(),
                reply: vec![0x01, 0x05, 0x00, 0x04, 0x74, 0x55, 0xD2, 0x00, 0x02],
            }),
            Duration::ZERO,
        );

        let rx1 = manager
            .send_frame("11:22:33:44:55:66", &[0x01, 0x04, 0x00, 0x74, 0x32, 0xAA, 0x00, 0x02], Duration::from_millis(10))
            .unwrap();
        assert!(!rx1.is_empty());
        assert_eq!(connect_count.load(Ordering::SeqCst), 1);

        // Second write reuses the cached stream.
        manager
            .send_frame("11-22-33-44-55-66", &[0x01, 0x03, 0x00, 0x46, 0x49, 0x00, 0x02], Duration::from_millis(10))
            .unwrap();
        assert_eq!(connect_count.load(Ordering::SeqCst), 1);

        // Simulate stale link: manager drops and reconnects once.
        fail_next_write.store(true, Ordering::SeqCst);
        manager
            .send_frame("11:22:33:44:55:66", &[0x01, 0x03, 0x00, 0x46, 0x49, 0x00, 0x02], Duration::from_millis(10))
            .unwrap();
        assert_eq!(connect_count.load(Ordering::SeqCst), 2);
        assert_eq!(writes.lock().unwrap().len(), 3);

        let diag = manager.diagnostic("11:22:33:44:55:66");
        assert!(diag.connected);
        assert_eq!(diag.connect_channel.as_deref(), Some("Mock SPP"));
        assert!(diag.last_tx_hex.is_some());
        assert!(diag.last_rx_hex.is_some());
        assert!(diag.last_error.is_none());

        manager.disconnect_all();
        assert!(!manager.diagnostic("11:22:33:44:55:66").connected);
    }
}
