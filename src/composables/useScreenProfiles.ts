import { ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { setTrayProfiles, syncProfileHotkeys } from '../api/common';
import { selectLcdClock } from '../api/games';
import { getLcdInfo } from '../api/system';
import { invokeCommand } from '../api/times-gate';
import { PC_MONITOR_CLOCK_ID, TEXT_IDS } from '../constants';
import type { ApiProfileInfo } from '../types/localApi';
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
import { setAmbientLight, type AmbientLight } from '../utils/ambientLight';
import { loadKnownDevices } from '../utils/knownDevices';
import { pruneStoredImages } from '../utils/screenImages';
import { normalizeConfig, sendConfigsToDevice } from '../utils/screenRender';
import { loadPcMonitorSettings, setPcMonitorEnabled } from './usePcMonitorSend';

/**
 * Per-device screen profiles / scenes (#40): five screen slots (each is either
 * a custom screen, PC Monitor, or the device's built-in dial), plus optional
 * brightness, RGB ambient light, and a global hotkey.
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

export function hasCustomContent(config: ScreenConfig | undefined): boolean {
  return !!config && (!!config.image || (config.texts && config.texts.length > 0));
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Restores the device's native dials for the given screen indices, clearing
 * previously uploaded custom images without flooding the Times Gate.
 *
 * Verified on a Times Gate: toggling ONE screen to another dial and back makes
 * the device redraw its native dials on all screens, whereas sending a burst
 * of `SetClockSelectId` commands across multiple screens can reboot it. So we
 * toggle only a single screen (with a brief pause between the two commands)
 * and clear our in-memory `screen_state` for all restored indices.
 */
export async function restoreDialsForScreens(ip: string, screenIndices: number[]): Promise<void> {
  if (screenIndices.length === 0) return;
  try {
    const info = await getLcdInfo(ip);
    const independence = selectedIndependence(info);
    if (!independence) return;
    const clocks = independence.lcd_list.map((lcd) => lcd.lcd_clock_id);
    const pivot = screenIndices.find((i) => !!clocks[i]);
    if (pivot !== undefined) {
      const clockId = clocks[pivot];
      const other = clocks.find((c) => c && c !== clockId) ?? PC_MONITOR_CLOCK_ID;
      await selectLcdClock(ip, info.device_id, independence.lcd_independence, pivot, other);
      await sleep(350);
      await selectLcdClock(ip, info.device_id, independence.lcd_independence, pivot, clockId);
      await sleep(250);
    }
    await invoke('clear_device_screens', { ipAddress: ip, screens: screenIndices });
  } catch (err) {
    console.error(`[Profiles] Failed to restore dials on ${ip}:`, err);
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

function normalizeProfile(raw: ScreenProfile): ScreenProfile {
  let pcMonitorScreen: number | null | undefined = raw.pcMonitorScreen;
  if (pcMonitorScreen === undefined && raw.pcMonitorEnabled !== undefined) {
    pcMonitorScreen = raw.pcMonitorEnabled === true ? 0 : raw.pcMonitorEnabled === false ? null : undefined;
  }
  return {
    id: raw.id,
    name: raw.name,
    screens: normalizeScreens(raw.screens),
    pcMonitorScreen: pcMonitorScreen ?? null,
    brightness: typeof raw.brightness === 'number' ? raw.brightness : null,
    ambientLight: raw.ambientLight ? { ...raw.ambientLight } : null,
    hotkey: raw.hotkey?.trim() || null,
  };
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
          .map(normalizeProfile)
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
  brightness?: number | null;
  ambientLight?: AmbientLight | null;
  hotkey?: string | null;
}

export interface UpdateProfilePatch {
  name?: string;
  brightness?: number | null;
  ambientLight?: AmbientLight | null;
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
  const currentScreens = readCurrentScreenConfigs(ip);
  const currentPc = loadPcMonitorSettings(ip);
  const screens = cloneScreens(currentScreens);
  const pcMonitorScreen = currentPc?.enabled ? currentPc.lcdIndex : null;

  const profile: ScreenProfile = {
    id: generateId(),
    name: input.name.trim(),
    screens,
    pcMonitorScreen,
    brightness: typeof input.brightness === 'number' ? input.brightness : null,
    ambientLight: input.ambientLight ? { ...input.ambientLight } : null,
    hotkey: input.hotkey?.trim() || null,
  };
  store.profiles.push(profile);
  store.activeId = profile.id;
  writeCurrentScreenConfigs(ip, cloneScreens(screens));
  screensRevision.value++;
  saveStoreAndSync(ip, store);

  return profile;
}

export function updateProfile(ip: string, profileId: string, patch: UpdateProfilePatch): void {
  const store = loadDeviceProfiles(ip);
  const target = store.profiles.find((p) => p.id === profileId);
  if (!target) return;
  if (patch.name !== undefined) target.name = patch.name.trim();
  if (patch.brightness !== undefined) target.brightness = patch.brightness;
  if (patch.ambientLight !== undefined) target.ambientLight = patch.ambientLight ? { ...patch.ambientLight } : null;
  if (patch.hotkey !== undefined) target.hotkey = patch.hotkey?.trim() || null;
  saveStoreAndSync(ip, store);
}

/**
 * Applies only the device-wide settings (brightness and RGB ambient light) of
 * `profileId` without re-uploading screens or restarting PC Monitor. Used when
 * the active profile is edited or newly created.
 */
export async function applyProfileDeviceSettings(ip: string, profileId: string): Promise<boolean> {
  const store = loadDeviceProfiles(ip);
  const profile = store.profiles.find((p) => p.id === profileId);
  if (!profile) return true;

  let ok = true;
  if (typeof profile.brightness === 'number') {
    try {
      await invokeCommand('set_brightness', { ipAddress: ip, value: profile.brightness });
    } catch (err) {
      console.error(`[Profiles] Error setting brightness on ${ip}:`, err);
      ok = false;
    }
  }
  if (profile.ambientLight) {
    try {
      await setAmbientLight(ip, profile.ambientLight);
    } catch (err) {
      console.error(`[Profiles] Error setting ambient light on ${ip}:`, err);
      ok = false;
    }
  }
  return ok;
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
 * Keeps the active profile's PC Monitor screen in sync when the user assigns
 * a screen to PC Monitor (or toggles it on the PC Monitor tab).
 */
export function syncActiveProfilePcMonitor(ip: string, screenIndex: number | null): void {
  const store = loadDeviceProfiles(ip);
  if (!store.activeId) return;
  const active = store.profiles.find((p) => p.id === store.activeId);
  if (!active || active.pcMonitorScreen === screenIndex) return;
  active.pcMonitorScreen = screenIndex;
  writeStore(ip, store);
}

/**
 * Activates `profileId` on `ip`: updates `screen_configs_<id>`, sends the five
 * screens (restoring native dials for empty slots), applies PC Monitor slot,
 * and optionally sets brightness and RGB ambient light.
 */
export async function applyProfile(ip: string, profileId: string): Promise<boolean> {
  const store = loadDeviceProfiles(ip);
  const profile = store.profiles.find((p) => p.id === profileId);
  if (!profile) return false;

  switchingProfileIps.value = { ...switchingProfileIps.value, [ip]: true };
  let ok = true;
  try {
    const prevScreens = readCurrentScreenConfigs(ip);
    // Only screens that previously had custom content and are now plain device
    // dials (neither custom nor PC Monitor) need a dial redraw; a screen getting
    // PC Monitor will already receive `SetClockSelectId(625)` below.
    const clearedToDialIndices: number[] = [];
    for (let i = 0; i < SCREEN_COUNT; i++) {
      if (
        hasCustomContent(prevScreens[i]) &&
        !hasCustomContent(profile.screens[i]) &&
        profile.pcMonitorScreen !== i
      ) {
        clearedToDialIndices.push(i);
      }
    }

    store.activeId = profile.id;
    writeStore(ip, store);
    writeCurrentScreenConfigs(ip, cloneScreens(profile.screens));
    screensRevision.value++;
    void syncTrayProfiles();

    // If Dota 2 game screens are currently active on this device, keep the new
    // profile saved so it restores when the match ends without fighting GSI.
    if (!localStorage.getItem(`dota2_restore_${ip}`)) {
      if (clearedToDialIndices.length > 0) {
        await restoreDialsForScreens(ip, clearedToDialIndices);
      }
      if (typeof profile.pcMonitorScreen === 'number') {
        try {
          await setPcMonitorEnabled(ip, true, profile.pcMonitorScreen);
        } catch (err) {
          console.error(`[Profiles] Error enabling PC Monitor on ${ip}:`, err);
          ok = false;
        }
      } else if (profile.pcMonitorScreen === null) {
        const currentPc = loadPcMonitorSettings(ip);
        if (currentPc?.enabled) {
          try {
            await setPcMonitorEnabled(ip, false);
          } catch (err) {
            console.error(`[Profiles] Error stopping PC Monitor on ${ip}:`, err);
            ok = false;
          }
        }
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

    if (profile.ambientLight) {
      try {
        await setAmbientLight(ip, profile.ambientLight);
      } catch (err) {
        console.error(`[Profiles] Error setting ambient light on ${ip}:`, err);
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

/** Returns a flat summary of all saved profiles across all devices (for Local HTTP API). */
export function getAllProfileSummaries(): ApiProfileInfo[] {
  const entries: ApiProfileInfo[] = [];
  for (const ip of allProfileIps()) {
    const store = loadDeviceProfiles(ip);
    for (const profile of store.profiles) {
      entries.push({
        device_ip: ip,
        profile_id: profile.id,
        profile_name: profile.name,
        active: store.activeId === profile.id,
      });
    }
  }
  return entries;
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
