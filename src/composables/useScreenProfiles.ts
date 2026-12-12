import { ref } from 'vue';
import { listen } from '@tauri-apps/api/event';

import { setTrayProfiles, syncProfileHotkeys } from '../api/common';
import { selectLcdClock } from '../api/dota2';
import { getLcdInfo } from '../api/system';
import { invokeCommand } from '../api/times-gate';
import { PC_MONITOR_CLOCK_ID, TEXT_IDS } from '../constants';
import type {
  DeviceProfileStore,
  HotkeyRegistrationError,
  ProfileHotkeyBinding,
  ProfileSwitchPayload,
  ScreenProfile,
  TrayProfileEntry,
} from '../types/profile';
import type { ScreenConfig, ScreenConfigs } from '../types/screen';
import { selectedIndependence } from '../types/system';
import { loadKnownDevices } from '../utils/knownDevices';
import { pruneStoredImages } from '../utils/screenImages';
import { normalizeConfig, sendConfigsToDevice } from '../utils/screenRender';
import { setPcMonitorEnabled } from './usePcMonitorSend';

/**
 * Per-device screen profiles (#40): five screen configs plus optional
 * brightness, PC Monitor on/off, and a global hotkey.
 *
 * Stored in `localStorage` under `screen_profiles_<ip>`. Activating a profile
 * copies its screens into `screen_configs_<encodeURIComponent(ip)>` so startup
 * re-send, Dota 2 restore, and the screen editor all work with the active set.
 */

export const PROFILE_KEY_PREFIX = 'screen_profiles_';
const SCREEN_COUNT = 5;

/** Bumped on any profile list or active-id change so views re-read reactively. */
export const profilesRevision = ref(0);
/** Bumped when a profile switch updates `screen_configs_<id>` so ScreenManager reloads. */
export const screensRevision = ref(0);
/** Per-IP flag while a profile is being applied to the device. */
export const switchingProfileIps = ref<Record<string, boolean>>({});
/** Hotkeys that Rust could not register (invalid or owned by another app). */
export const hotkeyErrors = ref<HotkeyRegistrationError[]>([]);

let listenerStarted = false;

function emptyConfig(screenIndex: number): ScreenConfig {
  return { screenIndex, texts: [], textIds: TEXT_IDS };
}

function hasCustomContent(config: ScreenConfig | undefined): boolean {
  return !!config && (!!config.image || (config.texts && config.texts.length > 0));
}

/**
 * Restores the device's native dials on screens that are empty in `screens`,
 * clearing any previously uploaded custom images both on the Times Gate and in
 * `screen_state.rs`. Uses the same toggle-and-restore trick as `useDota2.ts`.
 */
async function restoreDialsForEmptyScreens(ip: string, screens: ScreenConfigs): Promise<void> {
  const emptyIndices: number[] = [];
  for (let i = 0; i < SCREEN_COUNT; i++) {
    if (!hasCustomContent(screens[i])) emptyIndices.push(i);
  }
  if (emptyIndices.length === 0) return;

  try {
    const info = await getLcdInfo(ip);
    const independence = selectedIndependence(info);
    if (!independence) return;
    const clocks = independence.lcd_list.map((lcd) => lcd.lcd_clock_id);
    let redrawn = false;
    for (const i of emptyIndices) {
      const clockId = clocks[i];
      if (!clockId) continue;
      if (!redrawn) {
        const other = clocks.find((c) => c && c !== clockId) ?? PC_MONITOR_CLOCK_ID;
        await selectLcdClock(ip, info.device_id, independence.lcd_independence, i, other);
        redrawn = true;
      }
      await selectLcdClock(ip, info.device_id, independence.lcd_independence, i, clockId);
    }
  } catch (err) {
    console.error(`[Profiles] Failed to restore dials for empty screens on ${ip}:`, err);
  }
}

function normalizeScreens(raw: ScreenConfigs | null | undefined): ScreenConfigs {
  const result: ScreenConfigs = {};
  for (let i = 0; i < SCREEN_COUNT; i++) {
    const cfg = raw?.[i];
    result[i] = cfg ? normalizeConfig({ ...cfg, screenIndex: i }) : emptyConfig(i);
  }
  return result;
}

function cloneScreens(configs: ScreenConfigs): ScreenConfigs {
  return normalizeScreens(JSON.parse(JSON.stringify(configs)) as ScreenConfigs);
}

function screenConfigKey(ip: string): string {
  return `screen_configs_${encodeURIComponent(ip)}`;
}

export function readCurrentScreenConfigs(ip: string): ScreenConfigs {
  const stored = localStorage.getItem(screenConfigKey(ip));
  if (!stored) return normalizeScreens(null);
  try {
    return normalizeScreens(JSON.parse(stored) as ScreenConfigs);
  } catch {
    return normalizeScreens(null);
  }
}

function writeCurrentScreenConfigs(ip: string, screens: ScreenConfigs): void {
  localStorage.setItem(screenConfigKey(ip), JSON.stringify(screens));
}

export function loadDeviceProfiles(ip: string): DeviceProfileStore {
  if (!ip) return { activeId: null, profiles: [] };
  const raw = localStorage.getItem(`${PROFILE_KEY_PREFIX}${ip}`);
  if (!raw) return { activeId: null, profiles: [] };
  try {
    const parsed = JSON.parse(raw) as Partial<DeviceProfileStore>;
    const profiles = Array.isArray(parsed?.profiles)
      ? parsed.profiles
          .filter((p): p is ScreenProfile => !!p && typeof p.id === 'string' && typeof p.name === 'string')
          .map((p) => ({
            ...p,
            screens: normalizeScreens(p.screens),
          }))
      : [];
    const activeId =
      typeof parsed?.activeId === 'string' && profiles.some((p) => p.id === parsed.activeId)
        ? parsed.activeId
        : null;
    return { activeId, profiles };
  } catch {
    return { activeId: null, profiles: [] };
  }
}

function writeStore(ip: string, store: DeviceProfileStore): void {
  if (store.profiles.length === 0) {
    localStorage.removeItem(`${PROFILE_KEY_PREFIX}${ip}`);
  } else {
    localStorage.setItem(`${PROFILE_KEY_PREFIX}${ip}`, JSON.stringify(store));
  }
  profilesRevision.value++;
}

function saveStoreAndSync(ip: string, store: DeviceProfileStore): void {
  writeStore(ip, store);
  void syncTrayProfiles();
  void syncAllProfileHotkeys();
}

export interface CreateProfileInput {
  name: string;
  copyCurrentScreens: boolean;
  brightness?: number | null;
  pcMonitorEnabled?: boolean | null;
  pcMonitorScreen?: number | null;
  hotkey?: string | null;
}

export interface UpdateProfilePatch {
  name?: string;
  brightness?: number | null;
  pcMonitorEnabled?: boolean | null;
  pcMonitorScreen?: number | null;
  hotkey?: string | null;
}

function generateId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `p_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
}

export function createProfile(ip: string, input: CreateProfileInput): ScreenProfile {
  const store = loadDeviceProfiles(ip);
  const prevScreens = readCurrentScreenConfigs(ip);
  const screens = input.copyCurrentScreens ? cloneScreens(prevScreens) : normalizeScreens(null);
  const profile: ScreenProfile = {
    id: generateId(),
    name: input.name.trim(),
    screens,
    brightness: input.brightness ?? null,
    pcMonitorEnabled: input.pcMonitorEnabled ?? null,
    pcMonitorScreen: input.pcMonitorEnabled === true ? (input.pcMonitorScreen ?? null) : null,
    hotkey: input.hotkey?.trim() || null,
  };
  store.profiles.push(profile);
  store.activeId = profile.id;
  writeCurrentScreenConfigs(ip, cloneScreens(screens));
  screensRevision.value++;
  saveStoreAndSync(ip, store);

  if (
    !input.copyCurrentScreens &&
    !localStorage.getItem(`dota2_restore_${ip}`) &&
    Array.from({ length: SCREEN_COUNT }, (_, i) => hasCustomContent(prevScreens[i])).some(Boolean)
  ) {
    void restoreDialsForEmptyScreens(ip, screens);
  }

  return profile;
}

export function updateProfile(ip: string, profileId: string, patch: UpdateProfilePatch): void {
  const store = loadDeviceProfiles(ip);
  const target = store.profiles.find((p) => p.id === profileId);
  if (!target) return;
  if (patch.name !== undefined) target.name = patch.name.trim();
  if (patch.brightness !== undefined) target.brightness = patch.brightness;
  if (patch.pcMonitorEnabled !== undefined) {
    target.pcMonitorEnabled = patch.pcMonitorEnabled;
    if (patch.pcMonitorEnabled !== true) target.pcMonitorScreen = null;
  }
  if (patch.pcMonitorScreen !== undefined) {
    target.pcMonitorScreen = target.pcMonitorEnabled === true ? patch.pcMonitorScreen : null;
  }
  if (patch.hotkey !== undefined) target.hotkey = patch.hotkey?.trim() || null;
  saveStoreAndSync(ip, store);
}

export function deleteProfile(ip: string, profileId: string): void {
  const store = loadDeviceProfiles(ip);
  const nextProfiles = store.profiles.filter((p) => p.id !== profileId);
  if (nextProfiles.length === store.profiles.length) return;
  store.profiles = nextProfiles;
  if (store.activeId === profileId) {
    store.activeId = null;
  }
  saveStoreAndSync(ip, store);
  void pruneStoredImages();
}

/**
 * Keeps the active profile's screens in sync when the user edits a screen in
 * `ScreenManager.vue`, so switching away and back never loses edits.
 */
export function syncActiveProfileScreens(ip: string, screens: ScreenConfigs): void {
  const store = loadDeviceProfiles(ip);
  if (!store.activeId) return;
  const active = store.profiles.find((p) => p.id === store.activeId);
  if (!active) return;
  active.screens = cloneScreens(screens);
  writeStore(ip, store);
}

/**
 * Activates `profileId` on `ip`: updates `screen_configs_<id>`, sends the five
 * screens to the device, and applies optional brightness and PC Monitor state.
 */
export async function applyProfile(ip: string, profileId: string): Promise<boolean> {
  const store = loadDeviceProfiles(ip);
  const profile = store.profiles.find((p) => p.id === profileId);
  if (!profile) return false;

  switchingProfileIps.value = { ...switchingProfileIps.value, [ip]: true };
  let ok = true;
  try {
    const prevScreens = readCurrentScreenConfigs(ip);
    const needsDialRestore = Array.from(
      { length: SCREEN_COUNT },
      (_, i) => hasCustomContent(prevScreens[i]) && !hasCustomContent(profile.screens[i]),
    ).some(Boolean);

    store.activeId = profile.id;
    writeStore(ip, store);
    writeCurrentScreenConfigs(ip, cloneScreens(profile.screens));
    screensRevision.value++;
    void syncTrayProfiles();

    // If Dota 2 game screens are currently active on this device, keep the new
    // profile saved so it restores when the match ends without fighting GSI.
    if (!localStorage.getItem(`dota2_restore_${ip}`)) {
      if (needsDialRestore) {
        await restoreDialsForEmptyScreens(ip, profile.screens);
      }
      try {
        await sendConfigsToDevice(ip, profile.screens);
      } catch (err) {
        console.error(`[Profiles] Error sending screens to ${ip}:`, err);
        ok = false;
      }
    }

    if (typeof profile.brightness === 'number') {
      try {
        await invokeCommand('set_brightness', { ipAddress: ip, value: profile.brightness });
      } catch (err) {
        console.error(`[Profiles] Error setting brightness on ${ip}:`, err);
        ok = false;
      }
    }

    if (typeof profile.pcMonitorEnabled === 'boolean') {
      try {
        await setPcMonitorEnabled(ip, profile.pcMonitorEnabled, profile.pcMonitorScreen);
      } catch (err) {
        console.error(`[Profiles] Error toggling PC Monitor on ${ip}:`, err);
        ok = false;
      }
    }
  } finally {
    const next = { ...switchingProfileIps.value };
    delete next[ip];
    switchingProfileIps.value = next;
  }
  return ok;
}

function allProfileIps(): string[] {
  const ips: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(PROFILE_KEY_PREFIX)) {
      const ip = key.slice(PROFILE_KEY_PREFIX.length);
      if (ip) ips.push(ip);
    }
  }
  return ips.sort();
}

/** Pushes all devices' profiles to the native tray menu. */
export async function syncTrayProfiles(): Promise<void> {
  const known = new Map(loadKnownDevices().map((d) => [d.ip_address, d.name]));
  const entries: TrayProfileEntry[] = [];
  for (const ip of allProfileIps()) {
    const store = loadDeviceProfiles(ip);
    const deviceName = known.get(ip) || ip;
    for (const profile of store.profiles) {
      entries.push({
        device_ip: ip,
        device_name: deviceName,
        profile_id: profile.id,
        profile_name: profile.name,
        active: store.activeId === profile.id,
      });
    }
  }
  await setTrayProfiles(entries);
}

/** Registers every profile's global hotkey in Rust and records any conflicts. */
export async function syncAllProfileHotkeys(): Promise<HotkeyRegistrationError[]> {
  const bindings: ProfileHotkeyBinding[] = [];
  for (const ip of allProfileIps()) {
    const store = loadDeviceProfiles(ip);
    for (const profile of store.profiles) {
      if (profile.hotkey?.trim()) {
        bindings.push({
          device_ip: ip,
          profile_id: profile.id,
          shortcut: profile.hotkey.trim(),
        });
      }
    }
  }
  const errors = await syncProfileHotkeys(bindings);
  hotkeyErrors.value = errors;
  return errors;
}

/** Subscribes once to `profile-switch` events from the tray menu and global hotkeys. */
export async function initProfileListeners(): Promise<void> {
  if (listenerStarted) return;
  listenerStarted = true;
  try {
    await listen<ProfileSwitchPayload>('profile-switch', (event) => {
      const { device_ip, profile_id } = event.payload ?? {};
      if (device_ip && profile_id) {
        void applyProfile(device_ip, profile_id);
      }
    });
  } catch (err) {
    // Outside Tauri (plain browser dev without event mock) this is expected.
    console.warn('[Profiles] Could not attach profile-switch listener:', err);
  }
}
