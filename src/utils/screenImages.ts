import { invoke } from '@tauri-apps/api/core';

import type { ScreenConfig, ScreenConfigs, ScreenImage } from '../types/screen';
import { collectAssistantStoredImages } from './assistantMascots';

/**
 * Pictures chosen from disk are copied into the app data folder
 * (src-tauri/src/image_store.rs) and screens keep the copy's name, so moving
 * or deleting the original file doesn't change the screen.
 */

const CONFIG_PREFIX = 'screen_configs_';
const PROFILES_PREFIX = 'screen_profiles_';
const ASTROTOO_PREFIX = 'astrotoo_watchfaces_';

/** Stored this session but maybe not saved in a config yet: never pruned. */
const storedThisSession = new Set<string>();

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** Copies a picture chosen from disk into the app data folder. */
export async function storeLocalImage(path: string): Promise<ScreenImage> {
  const source = await invoke<string>('store_screen_image', { path });
  storedThisSession.add(source);
  return { type: 'stored', source, name: fileName(path) };
}

function configKeys(): string[] {
  const keys: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(CONFIG_PREFIX)) keys.push(key);
  }
  return keys;
}

function profileKeys(): string[] {
  const keys: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(PROFILES_PREFIX)) keys.push(key);
  }
  return keys;
}

function screensOf(configs: ScreenConfigs): ScreenConfig[] {
  return Object.values(configs).filter((c): c is ScreenConfig => !!c && typeof c === 'object');
}

/**
 * Older configs keep the path of the chosen file. Copies the files that are
 * still there and saves the configs with the copies; a missing file stays a
 * path, and the editor shows its error.
 */
export async function migrateLocalImages(): Promise<void> {
  const readConfigs = (key: string): ScreenConfigs | null => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? 'null');
    } catch {
      return null;
    }
  };

  for (const key of configKeys()) {
    const paths = new Set(
      screensOf(readConfigs(key) ?? {}).flatMap((c) => (c.image?.type === 'local' ? [c.image.source] : [])),
    );
    const copies = new Map<string, ScreenImage>();
    for (const path of paths) {
      try {
        copies.set(path, await storeLocalImage(path));
      } catch (error) {
        console.warn(`Screen picture ${path} could not be copied:`, error);
      }
    }
    if (copies.size === 0) continue;

    // Read again: the editor may have saved this device while the files were copied.
    const configs = readConfigs(key);
    if (!configs) continue;
    for (const config of screensOf(configs)) {
      const copy = config.image?.type === 'local' ? copies.get(config.image.source) : undefined;
      if (copy) config.image = copy;
    }
    localStorage.setItem(key, JSON.stringify(configs));
  }

  for (const key of profileKeys()) {
    const readStore = (): { activeId: string | null; profiles: { screens?: ScreenConfigs }[] } | null => {
      try {
        return JSON.parse(localStorage.getItem(key) ?? 'null');
      } catch {
        return null;
      }
    };
    const initial = readStore();
    if (!initial?.profiles) continue;
    const paths = new Set(
      initial.profiles.flatMap((p) =>
        screensOf(p.screens ?? {}).flatMap((c) => (c.image?.type === 'local' ? [c.image.source] : [])),
      ),
    );
    const copies = new Map<string, ScreenImage>();
    for (const path of paths) {
      try {
        copies.set(path, await storeLocalImage(path));
      } catch (error) {
        console.warn(`Screen picture ${path} could not be copied:`, error);
      }
    }
    if (copies.size === 0) continue;

    const latest = readStore();
    if (!latest?.profiles) continue;
    for (const profile of latest.profiles) {
      for (const config of screensOf(profile.screens ?? {})) {
        const copy = config.image?.type === 'local' ? copies.get(config.image.source) : undefined;
        if (copy) config.image = copy;
      }
    }
    localStorage.setItem(key, JSON.stringify(latest));
  }
}

/** Removes stored pictures that no saved screen or profile uses. */
export async function pruneStoredImages(): Promise<void> {
  const keep = new Set(storedThisSession);
  for (const key of configKeys()) {
    try {
      const configs: ScreenConfigs = JSON.parse(localStorage.getItem(key) ?? '{}');
      for (const config of screensOf(configs)) {
        if (config.image?.type === 'stored') keep.add(config.image.source);
      }
    } catch {
      return; // can't tell what that config uses: keep everything
    }
  }
  for (const key of profileKeys()) {
    try {
      const store = JSON.parse(localStorage.getItem(key) ?? '{}') as { profiles?: { screens?: ScreenConfigs }[] };
      for (const profile of store.profiles ?? []) {
        for (const config of screensOf(profile?.screens ?? {})) {
          if (config.image?.type === 'stored') keep.add(config.image.source);
        }
      }
    } catch {
      return; // can't tell what that profile uses: keep everything
    }
  }
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(ASTROTOO_PREFIX)) continue;
    try {
      const list = JSON.parse(localStorage.getItem(key) ?? '[]') as {
        backgroundImage?: ScreenConfig['image'];
        items?: { localAsset?: ScreenConfig['image'] }[];
      }[];
      for (const wf of Array.isArray(list) ? list : []) {
        if (wf?.backgroundImage?.type === 'stored') keep.add(wf.backgroundImage.source);
        for (const item of Array.isArray(wf?.items) ? wf.items : []) {
          if (item?.localAsset?.type === 'stored') keep.add(item.localAsset.source);
        }
      }
    } catch {
      return;
    }
  }
  for (const name of collectAssistantStoredImages()) {
    keep.add(name);
  }
  try {
    await invoke('prune_stored_images', { keep: [...keep] });
  } catch (error) {
    console.error('Error removing unused screen pictures:', error);
  }
}

/** At startup: copies pictures of older configs, then removes unused copies. */
export async function prepareScreenImages(): Promise<void> {
  try {
    await migrateLocalImages();
  } catch (error) {
    console.error('Error copying screen pictures:', error);
  }
  await pruneStoredImages();
}
