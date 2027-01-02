import { ASTROTOO_CANVAS_SIZE } from '../constants';
import type { AstroTooClockItem, SavedAstroTooWatchface } from '../types/astrotoo';
import type { ScreenImage } from '../types/screen';

export const ASTROTOO_WATCHFACES_PREFIX = 'astrotoo_watchfaces_';

function storageKey(ip: string): string {
  return `${ASTROTOO_WATCHFACES_PREFIX}${ip}`;
}

export function createAstroTooId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `wf-${Date.now()}-${Math.random().toString(16).slice(2, 10)}`;
}

function asNumber(value: unknown, fallback: number): number {
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

function asHexColor(value: unknown, fallback: string): string {
  if (typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value.trim())) {
    return value.trim().toLowerCase();
  }
  return fallback;
}

function asScreenImage(value: unknown): ScreenImage | undefined {
  if (!value || typeof value !== 'object') return undefined;
  const img = value as Partial<ScreenImage>;
  if (
    (img.type === 'stored' || img.type === 'local' || img.type === 'url') &&
    typeof img.source === 'string' &&
    img.source.trim().length > 0
  ) {
    return {
      type: img.type,
      source: img.source.trim(),
      ...(typeof img.name === 'string' && img.name.trim() ? { name: img.name.trim() } : {}),
    };
  }
  return undefined;
}

export function normalizeAstroTooItem(raw: Partial<AstroTooClockItem>, index: number): AstroTooClockItem {
  const aligRaw = Math.round(asNumber(raw.alig, 3));
  const alig = aligRaw === 4 || aligRaw === 3 || aligRaw === 5 ? aligRaw : 3;
  const rawId = typeof raw.item_id === 'string' ? raw.item_id.trim() : '';
  const localAsset = asScreenImage(raw.localAsset);

  return {
    item_id: rawId || `DispItem_${index + 1}`,
    disp: Math.max(0, Math.round(asNumber(raw.disp, 4))),
    font: Math.max(0, Math.round(asNumber(raw.font, 6))),
    size: Math.max(0, Math.min(280, Math.round(asNumber(raw.size, 64)))),
    x: Math.round(asNumber(raw.x, 0)),
    y: Math.round(asNumber(raw.y, 0)),
    w: Math.max(16, Math.min(ASTROTOO_CANVAS_SIZE, Math.round(asNumber(raw.w, 200)))),
    h: Math.max(16, Math.min(ASTROTOO_CANVAS_SIZE, Math.round(asNumber(raw.h, 80)))),
    alig,
    sep: Math.round(asNumber(raw.sep, 0)),
    angle: Math.round(asNumber(raw.angle, 0)),
    hier: Math.round(asNumber(raw.hier, index)),
    transp: Math.max(0, Math.min(100, Math.round(asNumber(raw.transp, 100)))),
    animation: Math.round(asNumber(raw.animation, 0)),
    image_id: Math.round(asNumber(raw.image_id, 0)),
    image_addr: typeof raw.image_addr === 'string' ? raw.image_addr.trim() : '',
    color_1: asHexColor(raw.color_1, '#ffffff'),
    color_2: asHexColor(raw.color_2, '#000000'),
    info: typeof raw.info === 'string' ? raw.info : '',
    ...(localAsset ? { localAsset } : {}),
  };
}

/** Strips client-only fields (`localAsset`) before sending items to Rust or exporting JSON. */
export function toWireAstroTooItems(items: AstroTooClockItem[]): Omit<AstroTooClockItem, 'localAsset'>[] {
  return items.map((item, idx) => {
    const normalized = normalizeAstroTooItem(item, idx);
    const { localAsset: _localAsset, ...wire } = normalized;
    return wire;
  });
}

export function createDefaultWatchface(name = 'AstroToo'): SavedAstroTooWatchface {
  return {
    id: createAstroTooId(),
    name,
    clockId: 0,
    backgroundColor: '#0f1219',
    items: [
      normalizeAstroTooItem(
        {
          item_id: 'DispItem_1',
          disp: 4,
          font: 6,
          size: 96,
          x: 60,
          y: 168,
          w: 360,
          h: 112,
          alig: 3,
          color_1: '#ffffff',
          color_2: '#000000',
        },
        0,
      ),
      normalizeAstroTooItem(
        {
          item_id: 'DispItem_2',
          disp: 153,
          font: 6,
          size: 36,
          x: 90,
          y: 288,
          w: 300,
          h: 52,
          alig: 3,
          color_1: '#9aa4ff',
          color_2: '#000000',
        },
        1,
      ),
    ],
    updatedAt: Date.now(),
  };
}

export function loadAstroTooWatchfaces(ip: string): SavedAstroTooWatchface[] {
  if (!ip) return [];
  try {
    const raw = localStorage.getItem(storageKey(ip));
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((entry): entry is Partial<SavedAstroTooWatchface> => !!entry && typeof entry === 'object')
      .map((entry) => ({
        id: typeof entry.id === 'string' && entry.id.trim() ? entry.id : createAstroTooId(),
        name: typeof entry.name === 'string' && entry.name.trim() ? entry.name.trim() : 'Watchface',
        clockId: Math.max(0, Math.trunc(asNumber(entry.clockId, 0))),
        backgroundColor: asHexColor(entry.backgroundColor, '#0f1219'),
        ...(entry.backgroundImage ? { backgroundImage: entry.backgroundImage } : {}),
        items: Array.isArray(entry.items)
          ? entry.items.map((item, idx) => normalizeAstroTooItem(item ?? {}, idx))
          : [],
        updatedAt: asNumber(entry.updatedAt, Date.now()),
      }));
  } catch {
    return [];
  }
}

export function saveAstroTooWatchfaces(ip: string, list: SavedAstroTooWatchface[]): void {
  if (!ip) return;
  localStorage.setItem(storageKey(ip), JSON.stringify(list));
}

/** Exports a watchface in AstroToo's `watchface-config.schema.json` format. */
export function exportWatchfaceJson(wf: SavedAstroTooWatchface): string {
  const items = toWireAstroTooItems(wf.items);
  return JSON.stringify(
    {
      ClockId: wf.clockId || 0,
      NameCn: wf.name,
      NameEn: wf.name,
      ItemIdList: items.map((item) => item.item_id),
      ItemList: items,
    },
    null,
    2,
  );
}

/** Parses an AstroToo watchface JSON file (`watchface-config.schema.json`). */
export function importWatchfaceJson(rawText: string): SavedAstroTooWatchface {
  const parsed = JSON.parse(rawText) as Record<string, unknown>;
  if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.ItemList)) {
    throw new Error('Invalid watchface JSON: missing ItemList');
  }
  const name =
    [parsed.NameEn, parsed.NameCn, parsed.ClockName]
      .find((v): v is string => typeof v === 'string' && v.trim().length > 0)
      ?.trim() || 'Imported Watchface';
  const items = parsed.ItemList.map((item, idx) =>
    normalizeAstroTooItem((item && typeof item === 'object' ? item : {}) as Partial<AstroTooClockItem>, idx),
  );
  return {
    id: createAstroTooId(),
    name,
    clockId: 0,
    backgroundColor: '#0f1219',
    items,
    updatedAt: Date.now(),
  };
}
