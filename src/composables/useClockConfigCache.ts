import { ref } from 'vue';

import {
  decodeDialPreview,
  getClockConfig,
  getStoreClockDetail,
} from '../api/clockStore';
import type { ClockConfigItem } from '../types/clockStore';

const MAX_CONCURRENCY = 6;
const MAX_DECODE_CONCURRENCY = 6;

export interface ClockPreviewMeta {
  name: string;
  previewUrl: string;
  loading?: boolean;
  failed?: boolean;
}

function cloudFamily(deviceType?: string | null): 'AstroToo' | 'LCD' {
  return deviceType === 'AstroToo' ? 'AstroToo' : 'LCD';
}

/** Matches `ClockConfigDrawer.vue`: true when at least one visible editable control exists. */
export function hasEditableClockConfig(items: ClockConfigItem[]): boolean {
  return items.some(
    (it) =>
      !it.invisible &&
      it.item_type !== 6 &&
      it.item_type !== 26 &&
      it.item_type !== 62 &&
      it.item_type !== 63 &&
      it.item_type !== 104 &&
      it.item_type !== 122,
  );
}

const availability = ref<Record<string, boolean>>({});
const inFlight = new Map<string, Promise<boolean>>();

const clockPreviews = ref<Record<string, ClockPreviewMeta>>({});
const previewInFlight = new Map<string, Promise<ClockPreviewMeta | null>>();

const decodedPreviews = ref<Record<string, string | null>>({});
const decodeInFlight = new Set<string>();
const decodeQueue: string[] = [];
let activeDecodes = 0;

function availabilityKey(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
): string {
  return `${cloudFamily(deviceType)}:${deviceId ?? 0}:${clockId}:${language}`;
}

function previewKey(deviceType: string | null | undefined, clockId: number): string {
  return `${cloudFamily(deviceType)}:${clockId}`;
}

export function setClockConfigAvailability(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
  hasConfig: boolean,
): void {
  if (clockId <= 0) return;
  availability.value[availabilityKey(deviceType, deviceId, clockId, language)] = hasConfig;
}

/** Reactive boolean: true only when we know this dial has configurable settings. */
export function hasClockConfig(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
): boolean {
  if (clockId <= 0) return false;
  return availability.value[availabilityKey(deviceType, deviceId, clockId, language)] === true;
}

/** Fetches (and caches) whether `clockId` has editable settings. */
export function checkClockHasConfig(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
): Promise<boolean> {
  if (clockId <= 0) return Promise.resolve(false);
  const key = availabilityKey(deviceType, deviceId, clockId, language);
  if (key in availability.value) return Promise.resolve(availability.value[key]);

  const existing = inFlight.get(key);
  if (existing) return existing;

  const task = getClockConfig(deviceId, deviceType, clockId, language)
    .then((cfg) => {
      const has = hasEditableClockConfig(cfg.items);
      availability.value[key] = has;
      return has;
    })
    .catch((err) => {
      console.warn(`[ClockStore] Could not check config for ClockId ${clockId}:`, err);
      return false;
    })
    .finally(() => {
      inFlight.delete(key);
    });

  inFlight.set(key, task);
  return task;
}

/** Checks configurability for a list of dial IDs with bounded concurrency. */
export async function prefetchClockConfigs(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockIds: number[],
  language: string,
  shouldContinue?: () => boolean,
): Promise<void> {
  const queue = [...new Set(clockIds)].filter((id) => {
    if (id <= 0) return false;
    const key = availabilityKey(deviceType, deviceId, id, language);
    return !(key in availability.value) && !inFlight.has(key);
  });
  if (queue.length === 0) return;

  let cursor = 0;
  const workers = Array.from({ length: Math.min(MAX_CONCURRENCY, queue.length) }, async () => {
    while (cursor < queue.length) {
      if (shouldContinue && !shouldContinue()) return;
      const id = queue[cursor++];
      await checkClockHasConfig(deviceType, deviceId, id, language);
    }
  });
  await Promise.allSettled(workers);
}

export function clearClockConfigCache(): void {
  availability.value = {};
}

export function getClockPreview(
  deviceType: string | null | undefined,
  clockId: number,
): ClockPreviewMeta | undefined {
  if (!Number.isFinite(clockId) || clockId <= 0) return undefined;
  return clockPreviews.value[previewKey(deviceType, clockId)];
}

export function setClockPreview(
  deviceType: string | null | undefined,
  clockId: number,
  name: string,
  previewUrl: string,
): void {
  if (!Number.isFinite(clockId) || clockId <= 0) return;
  const key = previewKey(deviceType, clockId);
  const existing = clockPreviews.value[key];
  clockPreviews.value[key] = {
    name: name || existing?.name || '',
    previewUrl: previewUrl || existing?.previewUrl || '',
    loading: false,
    failed: false,
  };
}

export function seedClockPreviews(
  deviceType: string | null | undefined,
  clocks: { clock_id: number; name: string; preview_url: string; device_image_url?: string }[],
): void {
  for (const c of clocks) {
    if (!Number.isFinite(c.clock_id) || c.clock_id <= 0) continue;
    const url = c.preview_url || c.device_image_url || '';
    const key = previewKey(deviceType, c.clock_id);
    const existing = clockPreviews.value[key];
    if (url) {
      clockPreviews.value[key] = {
        name: c.name || existing?.name || '',
        previewUrl: url,
        loading: false,
        failed: false,
      };
    } else if (c.name && !existing) {
      clockPreviews.value[key] = {
        name: c.name,
        previewUrl: '',
      };
    }
  }
}

export function resolveClockPreview(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockId: number,
): Promise<ClockPreviewMeta | null> {
  if (!Number.isFinite(clockId) || clockId <= 0) return Promise.resolve(null);
  const id = Math.trunc(clockId);
  const key = previewKey(deviceType, id);
  const existing = clockPreviews.value[key];
  if (existing && !existing.loading && (existing.previewUrl || existing.failed)) {
    return Promise.resolve(existing);
  }

  const inflight = previewInFlight.get(key);
  if (inflight) return inflight;

  clockPreviews.value[key] = {
    name: existing?.name ?? '',
    previewUrl: existing?.previewUrl ?? '',
    loading: true,
    failed: false,
  };

  const task = getStoreClockDetail(deviceId, deviceType, id)
    .then((detail) => {
      const meta: ClockPreviewMeta = {
        name: detail.name || existing?.name || '',
        previewUrl: detail.preview_url || detail.device_image_url || existing?.previewUrl || '',
        loading: false,
        failed: false,
      };
      clockPreviews.value[key] = meta;
      return meta;
    })
    .catch((err) => {
      console.warn(`[ClockStore] Could not resolve preview for ClockId ${id}:`, err);
      const meta: ClockPreviewMeta = {
        name: existing?.name ?? '',
        previewUrl: existing?.previewUrl ?? '',
        loading: false,
        failed: true,
      };
      clockPreviews.value[key] = meta;
      return meta;
    })
    .finally(() => {
      previewInFlight.delete(key);
    });

  previewInFlight.set(key, task);
  return task;
}

export async function prefetchClockPreviews(
  deviceType: string | null | undefined,
  deviceId: number | null | undefined,
  clockIds: number[],
): Promise<void> {
  const queue = [...new Set(clockIds.map((id) => Math.trunc(id)))].filter((id) => {
    if (!Number.isFinite(id) || id <= 0) return false;
    const key = previewKey(deviceType, id);
    const existing = clockPreviews.value[key];
    if (existing && !existing.loading && (existing.previewUrl || existing.failed)) return false;
    return !previewInFlight.has(key);
  });
  if (queue.length === 0) return;

  let cursor = 0;
  const workers = Array.from({ length: Math.min(MAX_CONCURRENCY, queue.length) }, async () => {
    while (cursor < queue.length) {
      const id = queue[cursor++];
      await resolveClockPreview(deviceType, deviceId, id);
    }
  });
  await Promise.allSettled(workers);
}

// ---------------------------------------------------------------------------
// Pixel-bean preview decoding cache (for extensionless Divoom CDN files)
// ---------------------------------------------------------------------------

const DIRECT_IMAGE_EXT_RE = /\.(webp|png|jpe?g|gif|svg|avif)(?:[?#].*)?$/i;

export function isDirectBrowserImageUrl(url: string): boolean {
  const trimmed = url.trim();
  if (!trimmed) return false;
  if (trimmed.startsWith('data:') || trimmed.startsWith('blob:')) return true;
  return DIRECT_IMAGE_EXT_RE.test(trimmed);
}

export function getDecodedPreview(url: string): string | null | undefined {
  return decodedPreviews.value[url];
}

export function isDecodingPreview(url: string): boolean {
  return decodeInFlight.has(url) || decodeQueue.includes(url);
}

function drainDecodeQueue(): void {
  while (activeDecodes < MAX_DECODE_CONCURRENCY && decodeQueue.length > 0) {
    const url = decodeQueue.shift()!;
    if (url in decodedPreviews.value || decodeInFlight.has(url)) continue;
    decodeInFlight.add(url);
    activeDecodes++;
    decodeDialPreview(url)
      .then((dataUrl) => {
        decodedPreviews.value[url] = dataUrl;
      })
      .catch((err) => {
        console.warn(`[ClockStore] Could not decode preview ${url}:`, err);
        decodedPreviews.value[url] = null;
      })
      .finally(() => {
        decodeInFlight.delete(url);
        activeDecodes--;
        drainDecodeQueue();
      });
  }
}

export function requestDecodedPreview(url: string): void {
  const trimmed = url.trim();
  if (!trimmed || isDirectBrowserImageUrl(trimmed)) return;
  if (trimmed in decodedPreviews.value) return;
  if (decodeInFlight.has(trimmed) || decodeQueue.includes(trimmed)) return;
  decodeQueue.push(trimmed);
  drainDecodeQueue();
}
