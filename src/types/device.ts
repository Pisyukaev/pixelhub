export type DeviceTransport = 'wifi' | 'bluetooth';

export interface DivoomDevice {
  name: string;
  mac_address: string | null;
  device_type: string;
  ip_address: string | null;
  signal_strength: number | null;
  is_connected: boolean;
  device_id: number | null;
  transport?: DeviceTransport;
  /** Frontend only: shown from memory (`utils/knownDevices.ts`), not in the last cloud scan. */
  remembered?: boolean;
}

/** `DeviceStatus` in device_commands.rs: how the device answers on the LAN. */
export type DeviceStatus = 'online' | 'token_required' | 'unreachable';

export interface NetworkSettings {
  ssid?: string;
  ip_address?: string;
  mac_address?: string;
  signal_strength?: number;
}

/** Mirrors `DeviceSettings` in models.rs: every field is `null` when the device didn't report it. */
export interface DeviceSettings {
  brightness: number | null;
  rotation_flag: number | null;
  date_format: string | null;
  time24_flag: number | null;
  temperature_mode: number | null;
  mirror_flag: number | null;
  light_switch: number | null;
}

export interface BtPairedDevice {
  name: string;
  address: string;
  is_connected: boolean;
  is_divoom: boolean;
  guessed_model: string;
}

export interface BtDiagnostic {
  platform_supported: boolean;
  connected: boolean;
  address: string;
  last_error: string | null;
  last_tx_hex: string | null;
  last_rx_hex: string | null;
  connect_channel: string | null;
}

export interface BtDeviceSettings {
  brightness: number | null;
  channel: number | null;
  raw_hex: string;
  got_reply: boolean;
}

export interface BtCommandResult {
  ack_ok: boolean | null;
  rx_hex: string;
}

export interface BtSendImageResult {
  frames_sent: number;
  total_frames: number;
  truncated: boolean;
  packets_sent: number;
  matrix_size: number;
  rx_hex: string;
}

export interface BtClockOptions {
  time24: boolean;
  clock_type: number;
  show_time: boolean;
  show_weather: boolean;
  show_temp: boolean;
  show_calendar: boolean;
  color: string;
}

export interface BtLightingOptions {
  color: string;
  brightness: number;
  pattern: number;
  power_on: boolean;
}
