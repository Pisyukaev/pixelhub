import type { ScreenConfigs } from './screen';

export interface ScreenProfile {
  id: string;
  name: string;
  screens: ScreenConfigs;
  /** Optional brightness (0–100); null/undefined = leave unchanged. */
  brightness?: number | null;
  /** Optional PC Monitor on/off; null/undefined = leave unchanged. */
  pcMonitorEnabled?: boolean | null;
  /** Screen index (0–4) for PC Monitor when `pcMonitorEnabled === true`; null/undefined = keep current. */
  pcMonitorScreen?: number | null;
  /** Optional global hotkey string (e.g. "Ctrl+Alt+1"); null/undefined = none. */
  hotkey?: string | null;
}

export interface DeviceProfileStore {
  activeId: string | null;
  profiles: ScreenProfile[];
}

export interface TrayProfileEntry {
  device_ip: string;
  device_name: string;
  profile_id: string;
  profile_name: string;
  active: boolean;
}

export interface ProfileHotkeyBinding {
  device_ip: string;
  profile_id: string;
  shortcut: string;
}

export interface HotkeyRegistrationError {
  device_ip: string;
  profile_id: string;
  shortcut: string;
  error: string;
}

export interface ProfileSwitchPayload {
  device_ip: string;
  profile_id: string;
}
