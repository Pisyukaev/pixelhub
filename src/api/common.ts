import { invoke } from '@tauri-apps/api/core';

import type { DeviceStatus, DivoomDevice } from '../types/device';
import type {
  HotkeyRegistrationError,
  ProfileHotkeyBinding,
  TrayProfileEntry,
} from '../types/profile';

export const scanDevices = async (): Promise<DivoomDevice[]> => {
  try {
    return await invoke<DivoomDevice[]>('scan_devices');
  } catch (err) {
    console.error('Error scanning devices:', err);
    return [];
  }
};

/** Relabels the tray menu (built in Rust) in the UI language. */
export const setTrayLabels = async (show: string, quit: string, profiles?: string): Promise<void> => {
  try {
    await invoke('set_tray_labels', { show, quit, profiles });
  } catch (err) {
    console.error('Error setting tray labels:', err);
  }
};

/** Updates the screen profile entries shown in the tray menu. */
export const setTrayProfiles = async (profiles: TrayProfileEntry[]): Promise<void> => {
  try {
    await invoke('set_tray_profiles', { profiles });
  } catch (err) {
    console.error('Error setting tray profiles:', err);
  }
};

/** Registers all configured profile hotkeys in Rust, returning any that failed. */
export const syncProfileHotkeys = async (
  bindings: ProfileHotkeyBinding[],
): Promise<HotkeyRegistrationError[]> => {
  try {
    return await invoke<HotkeyRegistrationError[]>('sync_profile_hotkeys', { bindings });
  } catch (err) {
    console.error('Error syncing profile hotkeys:', err);
    return [];
  }
};

/** How the device at `ipAddress` answers on the LAN (no cloud needed). */
export const checkDevice = async (ipAddress: string, deviceType?: string): Promise<DeviceStatus> => {
  try {
    return await invoke<DeviceStatus>('check_device', {
      ipAddress,
      deviceType: deviceType ?? null,
    });
  } catch (err) {
    console.error('Error checking device:', err);
    return 'unreachable';
  }
};
