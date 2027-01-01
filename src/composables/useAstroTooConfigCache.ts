import { ref } from 'vue';

import { astrotooGetClockConfig, astrotooGetStoreClockDetail } from '../api/astrotoo';
import type { AstroTooClockConfigItem } from '../types/astrotoo';

const MAX_CONCURRENCY = 6;

export interface AstroTooClockPreviewMeta {
  name: string;
  previewUrl: string;
  loading?: boolean;
  failed?: boolean;
}

/** Matches `AstroTooClockConfigDrawer.vue`: true when at least one visible editable control exists. */
export function hasEditableClockConfig(items: AstroTooClockConfigItem[]): boolean {
  return items.some(
    (it) =>
      !it.invisible &&
      it.item_type !== 6 &&
      it.item_type !== 26 &&
      it.item_type !== 62 &&
      it.item_type !== 63,
  );
}

const availability = ref<Record<string, boolean>>({});
const inFlight = new Map<string, Promise<boolean>>();

const clockPreviews = ref<Record<number, AstroTooClockPreviewMeta>>({});
const previewInFlight = new Map<number, Promise<AstroTooClockPreviewMeta | null>>();

function cacheKey(deviceId: number | null | undefined, clockId: number, language: string): string {
  return `${deviceId ?? 0}:${clockId}:${language}`;
}

export function setClockConfigAvailability(
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
  hasConfig: boolean,
): void {
  if (clockId <= 0) return;
  availability.value[cacheKey(deviceId, clockId, language)] = hasConfig;
}

/** Reactive boolean: true only when we know this watchface has configurable settings. */
export function hasClockConfig(
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
): boolean {
  if (clockId <= 0) return false;
  return availability.value[cacheKey(deviceId, clockId, language)] === true;
}

/** Fetches (and caches) whether `clockId` has editable settings. */
export function checkClockHasConfig(
  deviceId: number | null | undefined,
  clockId: number,
  language: string,
): Promise<boolean> {
  if (clockId <= 0) return Promise.resolve(false);
  const key = cacheKey(deviceId, clockId, language);
  if (key in availability.value) return Promise.resolve(availability.value[key]);

  const existing = inFlight.get(key);
  if (existing) return existing;

  const task = astrotooGetClockConfig(deviceId, clockId, language)
    .then((cfg) => {
      const has = hasEditableClockConfig(cfg.items);
      availability.value[key] = has;
      return has;
    })
    .catch((err) => {
      console.warn(`[AstroToo] Could not check config for ClockId ${clockId}:`, err);
      return false;
    })
    .finally(() => {
      inFlight.delete(key);
    });

  inFlight.set(key, task);
  return task;
}

/** Checks configurability for a list of watchface IDs with bounded concurrency. */
export async function prefetchClockConfigs(
  deviceId: number | null | undefined,
  clockIds: number[],
  language: string,
  shouldContinue?: () => boolean,
): Promise<void> {
  const queue = [...new Set(clockIds)].filter((id) => {
    if (id <= 0) return false;
    const key = cacheKey(deviceId, id, language);
    return !(key in availability.value) && !inFlight.has(key);
  });
  if (queue.length === 0) return;

  let cursor = 0;
  const workers = Array.from({ length: Math.min(MAX_CONCURRENCY, queue.length) }, async () => {
    while (cursor < queue.length) {
      if (shouldContinue && !shouldContinue()) return;
      const id = queue[cursor++];
      await checkClockHasConfig(deviceId, id, language);
    }
  });
  await Promise.allSettled(workers);
}

export function clearClockConfigCache(): void {
  availability.value = {};
}

export function getClockPreview(clockId: number): AstroTooClockPreviewMeta | undefined {
  if (!Number.isFinite(clockId) || clockId <= 0) return undefined;
  return clockPreviews.value[clockId];
}

export function setClockPreview(clockId: number, name: string, previewUrl: string): void {
  if (!Number.isFinite(clockId) || clockId <= 0) return;
  const existing = clockPreviews.value[clockId];
  clockPreviews.value[clockId] = {
    name: name || existing?.name || '',
    previewUrl: previewUrl || existing?.previewUrl || '',
    loading: false,
    failed: false,
  };
}

export function seedClockPreviews(
  clocks: { clock_id: number; name: string; preview_url: string; device_image_url?: string }[],
): void {
  for (const c of clocks) {
    if (!Number.isFinite(c.clock_id) || c.clock_id <= 0) continue;
    const url = c.preview_url || c.device_image_url || '';
    const existing = clockPreviews.value[c.clock_id];
    if (url) {
      clockPreviews.value[c.clock_id] = {
        name: c.name || existing?.name || '',
        previewUrl: url,
        loading: false,
        failed: false,
      };
    } else if (c.name && !existing) {
      clockPreviews.value[c.clock_id] = {
        name: c.name,
        previewUrl: '',
      };
    }
  }
}

export function resolveClockPreview(
  deviceId: number | null | undefined,
  clockId: number,
): Promise<AstroTooClockPreviewMeta | null> {
  if (!Number.isFinite(clockId) || clockId <= 0) return Promise.resolve(null);
  const id = Math.trunc(clockId);
  const existing = clockPreviews.value[id];
  if (existing && !existing.loading && (existing.previewUrl || existing.failed)) {
    return Promise.resolve(existing);
  }

  const inflight = previewInFlight.get(id);
  if (inflight) return inflight;

  clockPreviews.value[id] = {
    name: existing?.name ?? '',
    previewUrl: existing?.previewUrl ?? '',
    loading: true,
    failed: false,
  };

  const task = astrotooGetStoreClockDetail(deviceId, id)
    .then((detail) => {
      const meta: AstroTooClockPreviewMeta = {
        name: detail.name || existing?.name || '',
        previewUrl: detail.preview_url || detail.device_image_url || existing?.previewUrl || '',
        loading: false,
        failed: false,
      };
      clockPreviews.value[id] = meta;
      return meta;
    })
    .catch((err) => {
      console.warn(`[AstroToo] Could not resolve preview for ClockId ${id}:`, err);
      const meta: AstroTooClockPreviewMeta = {
        name: existing?.name ?? '',
        previewUrl: existing?.previewUrl ?? '',
        loading: false,
        failed: true,
      };
      clockPreviews.value[id] = meta;
      return meta;
    })
    .finally(() => {
      previewInFlight.delete(id);
    });

  previewInFlight.set(id, task);
  return task;
}

export async function prefetchClockPreviews(
  deviceId: number | null | undefined,
  clockIds: number[],
): Promise<void> {
  const queue = [...new Set(clockIds.map((id) => Math.trunc(id)))].filter((id) => {
    if (!Number.isFinite(id) || id <= 0) return false;
    const existing = clockPreviews.value[id];
    if (existing && !existing.loading && (existing.previewUrl || existing.failed)) return false;
    return !previewInFlight.has(id);
  });
  if (queue.length === 0) return;

  let cursor = 0;
  const workers = Array.from({ length: Math.min(MAX_CONCURRENCY, queue.length) }, async () => {
    while (cursor < queue.length) {
      const id = queue[cursor++];
      await resolveClockPreview(deviceId, id);
    }
  });
  await Promise.allSettled(workers);
}
