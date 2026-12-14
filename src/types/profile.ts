import type { AmbientLight } from '../utils/ambientLight';
import type { ScreenConfigs } from './screen';

export type ScreenSlotMode = 'dial' | 'custom' | 'pcMonitor';

export interface ScreenProfile {
  id: string;
  name: string;
  screens: ScreenConfigs;
  /** Screen index (0–4) showing PC Monitor, or null if PC Monitor is off in this profile. */
  pcMonitorScreen?: number | null;
  /** Optional brightness (0–100); null/undefined = leave unchanged. */
  brightness?: number | null;
  /** Optional RGB ambient light; null/undefined = leave unchanged. */
  ambientLight?: AmbientLight | null;
  /** Optional global hotkey string (e.g. "Ctrl+Alt+1"); null/undefined = none. */
  hotkey?: string | null;
  /** @deprecated Legacy field from early prototype; normalized into `pcMonitorScreen`. */
  pcMonitorEnabled?: boolean | null;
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
