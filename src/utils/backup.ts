import { invoke } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';

import type { ScreenConfigs } from '../types/screen';
import { collectAssistantStoredImages } from './assistantMascots';

/**
 * Backup of the app's settings (#41). Nearly everything lives in localStorage,
 * so reinstalling the app, moving to another PC or clearing WebView data loses
 * it. A backup is a zip (src-tauri/src/backup.rs) with `settings.json` (a
 * `BackupFile`) and the stored screen pictures.
 *
 * Only the keys below go in. A new localStorage key must be added here, or it
 * is neither saved nor restored.
 */

export const BACKUP_FORMAT = 'pixelhub-backup';
/** Bump when the format changes in a way an older app can't read. */
export const BACKUP_VERSION = 1;

const APP_KEYS = ['known_devices', 'device_ips', 'divoom-monitor-theme', 'app_locale', 'assistant_mascots'];
/** Per-device keys: the prefix plus the device's IP (or route id for screens). */
const DEVICE_PREFIXES = {
  screens: 'screen_configs_',
  profiles: 'screen_profiles_',
  pcMonitor: 'pc_monitor_',
  games: 'dota2_',
  cs2Games: 'cs2_',
  media: 'media_',
  assistants: 'assistants_',
  lcdIndependence: 'lcd_independence_',
  ambientLight: 'ambient_light_',
  powerSchedule: 'power_schedule_',
  tools: 'tools_',
  astrotooWatchfaces: 'astrotoo_watchfaces_',
  token: 'local_token_',
} as const;
/** A running match's restore state and what the cloud showed: stale in a backup. */
const SKIPPED_PREFIXES = ['dota2_restore_', 'dota2_dials_', 'game_restore_', 'game_dials_', 'media_restore_', 'media_dials_', 'assistants_restore_', 'assistants_astrotoo_clock_', 'dial_state_', 'astrotoo_settings_'];

export type DeviceItem = Exclude<keyof typeof DEVICE_PREFIXES, 'lcdIndependence' | 'cs2Games'>;

export interface BackupFile {
  format: typeof BACKUP_FORMAT;
  version: number;
  app_version: string;
  /** ISO time */
  created_at: string;
  /** localStorage keys and their values as stored. */
  storage: Record<string, string>;
  /** The Rust-side setting (app_settings.rs); null if it couldn't be read. */
  close_to_tray: boolean | null;
}

/** Which device a key belongs to, and what it is; null for app-wide keys. */
function deviceKey(key: string): { device: string; item: keyof typeof DEVICE_PREFIXES } | null {
  if (SKIPPED_PREFIXES.some((p) => key.startsWith(p))) return null;
  for (const [item, prefix] of Object.entries(DEVICE_PREFIXES)) {
    if (key.startsWith(prefix)) {
      const rest = key.slice(prefix.length);
      // Screen configs are keyed by the route id: an encoded IP.
      const device = item === 'screens' ? safeDecode(rest) : rest;
      return { device, item: item as keyof typeof DEVICE_PREFIXES };
    }
  }
  return null;
}

function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function isBackupKey(key: string, withTokens: boolean): boolean {
  if (APP_KEYS.includes(key)) return true;
  const owner = deviceKey(key);
  return !!owner && (withTokens || owner.item !== 'token');
}

function currentStorage(withTokens: boolean): Record<string, string> {
  const storage: Record<string, string> = {};
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key && isBackupKey(key, withTokens)) storage[key] = localStorage.getItem(key) ?? '';
  }
  return storage;
}

/** Stored pictures the screen configs and profiles in `storage` use. */
function storedImages(storage: Record<string, string>): string[] {
  const names = new Set<string>();
  const collectFromConfigs = (configs: ScreenConfigs | undefined) => {
    for (const config of Object.values(configs ?? {})) {
      if (config && typeof config === 'object' && config.image?.type === 'stored') names.add(config.image.source);
    }
  };
  for (const [key, value] of Object.entries(storage)) {
    if (key.startsWith(DEVICE_PREFIXES.screens)) {
      try {
        collectFromConfigs(JSON.parse(value) as ScreenConfigs);
      } catch {
        // A broken config is kept as it is; it has no pictures to add.
      }
    } else if (key.startsWith(DEVICE_PREFIXES.profiles)) {
      try {
        const store = JSON.parse(value) as { profiles?: { screens?: ScreenConfigs }[] };
        for (const profile of store?.profiles ?? []) {
          collectFromConfigs(profile?.screens);
        }
      } catch {
        // Same: ignore broken profile JSON.
      }
    } else if (key.startsWith(DEVICE_PREFIXES.astrotooWatchfaces)) {
      try {
        const list = JSON.parse(value) as {
          backgroundImage?: ScreenConfigs[number]['image'];
          items?: { localAsset?: ScreenConfigs[number]['image'] }[];
        }[];
        for (const wf of Array.isArray(list) ? list : []) {
          if (wf?.backgroundImage?.type === 'stored') names.add(wf.backgroundImage.source);
          for (const item of Array.isArray(wf?.items) ? wf.items : []) {
            if (item?.localAsset?.type === 'stored') names.add(item.localAsset.source);
          }
        }
      } catch {
        // Ignore broken AstroToo watchface JSON.
      }
    } else if (key === 'assistant_mascots') {
      for (const name of collectAssistantStoredImages(value)) {
        names.add(name);
      }
    }
  }
  return [...names];
}

/** True if any LocalToken is saved: the export then asks whether to include them. */
export function hasLocalTokens(): boolean {
  return Object.keys(currentStorage(true)).some((key) => key.startsWith(DEVICE_PREFIXES.token));
}

/** Writes a backup to `path`; returns how many pictures it holds. */
export async function exportBackup(path: string, withTokens: boolean): Promise<number> {
  const storage = currentStorage(withTokens);
  let closeToTray: boolean | null = null;
  try {
    closeToTray = await invoke<boolean>('get_close_to_tray');
  } catch {
    // Left out: the import then keeps the current setting.
  }
  const file: BackupFile = {
    format: BACKUP_FORMAT,
    version: BACKUP_VERSION,
    app_version: await getVersion().catch(() => ''),
    created_at: new Date().toISOString(),
    storage,
    close_to_tray: closeToTray,
  };
  return invoke<number>('export_backup', {
    path,
    settings: JSON.stringify(file, null, 2),
    images: storedImages(storage),
  });
}

export interface BackupDevice {
  /** IP address (or the route id of a device without one). */
  device: string;
  /** Name from the backup's device list, if it is there. */
  name: string | null;
  items: DeviceItem[];
  /** This app has settings for the device now, which the backup replaces. */
  replaces: boolean;
}

export interface BackupPreview {
  path: string;
  file: BackupFile;
  devices: BackupDevice[];
  hasTokens: boolean;
  /** Pictures in the file; screens whose picture is missing show without it. */
  images: number;
  missingImages: number;
}

/** Errors with a code the settings page explains. */
export class BackupError extends Error {
  constructor(readonly code: 'not_a_backup' | 'newer_version', message: string) {
    super(message);
  }
}

function parseBackup(text: string): BackupFile {
  let file: BackupFile;
  try {
    file = JSON.parse(text);
  } catch {
    throw new BackupError('not_a_backup', 'settings.json is not JSON');
  }
  if (file?.format !== BACKUP_FORMAT || typeof file.storage !== 'object' || file.storage === null) {
    throw new BackupError('not_a_backup', 'not a PixelHub backup');
  }
  if (typeof file.version !== 'number' || file.version > BACKUP_VERSION) {
    throw new BackupError('newer_version', `backup version ${file.version}`);
  }
  // Only known keys with string values are ever written back.
  file.storage = Object.fromEntries(
    Object.entries(file.storage).filter(([key, value]) => typeof value === 'string' && isBackupKey(key, true)),
  );
  return file;
}

/** Reads a backup file and describes what importing it would change. Changes nothing. */
export async function readBackup(path: string): Promise<BackupPreview> {
  let contents: { settings: string; images: string[] };
  try {
    contents = await invoke('read_backup_file', { path });
  } catch (error) {
    const message = String(error);
    if (message.includes('NOT_A_BACKUP')) throw new BackupError('not_a_backup', message);
    throw error;
  }
  const file = parseBackup(contents.settings);

  let names = new Map<string, string>();
  try {
    const known: { ip_address?: string; name?: string }[] = JSON.parse(file.storage.known_devices ?? '[]');
    names = new Map(known.flatMap((d) => (d?.ip_address && d.name ? [[d.ip_address, d.name]] : [])));
  } catch {
    // Devices are then shown by IP.
  }

  const current = currentStorage(true);
  const byDevice = new Map<string, BackupDevice>();
  for (const key of Object.keys(file.storage)) {
    const owner = deviceKey(key);
    if (!owner) continue;
    let device = byDevice.get(owner.device);
    if (!device) {
      device = { device: owner.device, name: names.get(owner.device) ?? null, items: [], replaces: false };
      byDevice.set(owner.device, device);
    }
    const item = owner.item === 'cs2Games' ? 'games' : owner.item;
    if (item !== 'lcdIndependence' && !device.items.includes(item)) device.items.push(item);
    if (key in current) device.replaces = true;
  }

  const inFile = new Set(contents.images);
  const used = storedImages(file.storage);
  return {
    path,
    file,
    devices: [...byDevice.values()].filter((d) => d.items.length > 0),
    hasTokens: Object.keys(file.storage).some((key) => key.startsWith(DEVICE_PREFIXES.token)),
    images: used.filter((name) => inFile.has(name)).length,
    missingImages: used.filter((name) => !inFile.has(name)).length,
  };
}

/**
 * Restores the backup's pictures and settings. Keys in the backup replace the
 * current ones; others are kept (a backup without LocalTokens keeps the current
 * tokens). Reload the window afterwards so every part of the app reads them.
 */
export async function applyBackup(preview: BackupPreview): Promise<void> {
  await invoke('restore_backup_images', { path: preview.path });
  for (const [key, value] of Object.entries(preview.file.storage)) {
    localStorage.setItem(key, value);
  }
  if (preview.file.close_to_tray !== null && typeof preview.file.close_to_tray === 'boolean') {
    await invoke('set_close_to_tray', { enabled: preview.file.close_to_tray });
  }
}
