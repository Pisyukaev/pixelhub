import type { ScreenConfig, TextElement } from '../types/screen';
import { loadScreenImage, SCREEN_SIZE, type ScreenPainter } from './screenRender';

/**
 * Shared canvas & layout helpers for game screens (Dota 2, CS2).
 */
export interface GameScreen {
  config: ScreenConfig;
  paint: ScreenPainter;
  /** Optional animated GIF background (`data:image/gif;base64,...`); `null` falls back to `paint`. */
  animatedBackground?: () => Promise<string | null>;
  /** Changes when the background must be re-sent. */
  signature: string;
}

export const LABEL_FONT = '"Segoe UI", Verdana, sans-serif';

/**
 * A value the device draws, starting at `x`: `font` is a DEVICE_FONTS id.
 * Always left-aligned: on a Times Gate (2026-11-27, webcam) type-23 texts
 * ignored `align: 2` and were drawn from the left edge of their area, so
 * "centered" values are placed by x for their usual length instead.
 */
export function live(
  id: number,
  content: string,
  x: number,
  y: number,
  color: string,
  font = 4,
): TextElement {
  return { id, content, x, y, deviceFont: font, color, alignment: 1 };
}

export function label(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  color: string,
  size = 9,
  align: CanvasTextAlign = 'center',
) {
  ctx.font = `bold ${size}px ${LABEL_FONT}`;
  ctx.fillStyle = color;
  ctx.textAlign = align;
  ctx.textBaseline = 'top';
  ctx.fillText(text, x, y);
}

export function verticalGradient(
  ctx: CanvasRenderingContext2D,
  top: string,
  bottom: string,
  y0 = 0,
  y1 = SCREEN_SIZE,
) {
  const g = ctx.createLinearGradient(0, y0, 0, y1);
  g.addColorStop(0, top);
  g.addColorStop(1, bottom);
  ctx.fillStyle = g;
  ctx.fillRect(0, y0, SCREEN_SIZE, y1 - y0);
}

export function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

/** Draws `img` into the box like CSS `object-fit: cover`. */
export function drawCoverInto(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  x: number,
  y: number,
  w: number,
  h: number,
) {
  const scale = Math.max(w / img.naturalWidth, h / img.naturalHeight);
  const sw = w / scale;
  const sh = h / scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, (img.naturalWidth - sw) / 2, (img.naturalHeight - sh) / 2, sw, sh, x, y, w, h);
}

/** Draws `img` centered inside the box like CSS `object-fit: contain`. */
export function drawContainInto(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  x: number,
  y: number,
  w: number,
  h: number,
) {
  const scale = Math.min(w / img.naturalWidth, h / img.naturalHeight);
  const dw = img.naturalWidth * scale;
  const dh = img.naturalHeight * scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, x + (w - dw) / 2, y + (h - dh) / 2, dw, dh);
}

const opaqueBoundsCache = new Map<string, { sx: number; sy: number; sw: number; sh: number }>();

/** Finds the tight bounding box of non-transparent pixels in `img` (cached by URL). */
function getOpaqueBounds(img: HTMLImageElement): { sx: number; sy: number; sw: number; sh: number } {
  const cached = opaqueBoundsCache.get(img.src);
  if (cached) return cached;
  const iw = img.naturalWidth;
  const ih = img.naturalHeight;
  const fallback = { sx: 0, sy: 0, sw: iw, sh: ih };
  if (!iw || !ih) return fallback;

  const probe = document.createElement('canvas');
  const maxDim = 128;
  const scale = Math.min(1, maxDim / Math.max(iw, ih));
  const pw = Math.max(1, Math.round(iw * scale));
  const ph = Math.max(1, Math.round(ih * scale));
  probe.width = pw;
  probe.height = ph;
  const pctx = probe.getContext('2d', { willReadFrequently: true });
  if (!pctx) return fallback;

  try {
    pctx.drawImage(img, 0, 0, pw, ph);
    const { data } = pctx.getImageData(0, 0, pw, ph);
    let minX = pw;
    let minY = ph;
    let maxX = -1;
    let maxY = -1;
    for (let y = 0; y < ph; y++) {
      for (let x = 0; x < pw; x++) {
        if (data[(y * pw + x) * 4 + 3] > 16) {
          if (x < minX) minX = x;
          if (x > maxX) maxX = x;
          if (y < minY) minY = y;
          if (y > maxY) maxY = y;
        }
      }
    }
    if (maxX < minX || maxY < minY) return fallback;
    const sx = Math.max(0, Math.floor((minX / pw) * iw) - 1);
    const sy = Math.max(0, Math.floor((minY / ph) * ih) - 1);
    const ex = Math.min(iw, Math.ceil(((maxX + 1) / pw) * iw) + 1);
    const ey = Math.min(ih, Math.ceil(((maxY + 1) / ph) * ih) + 1);
    const bounds = { sx, sy, sw: Math.max(1, ex - sx), sh: Math.max(1, ey - sy) };
    opaqueBoundsCache.set(img.src, bounds);
    return bounds;
  } catch {
    return fallback;
  }
}

/**
 * Like `drawContainInto`, but trims transparent margins first so Steam weapon
 * renders fill the target box as large as possible on 128 × 128 LCDs.
 */
export function drawTrimmedContainInto(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  x: number,
  y: number,
  w: number,
  h: number,
) {
  const { sx, sy, sw, sh } = getOpaqueBounds(img);
  const scale = Math.min(w / sw, h / sh);
  const dw = sw * scale;
  const dh = sh * scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, sx, sy, sw, sh, x + (w - dw) / 2, y + (h - dh) / 2, dw, dh);
}

export async function loadUrl(url: string): Promise<HTMLImageElement | null> {
  try {
    return await loadScreenImage({ type: 'url', source: url });
  } catch {
    return null;
  }
}

export function drawBarTrack(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  fill: string,
  border: string,
) {
  roundRect(ctx, x, y, w, h, 2);
  ctx.fillStyle = fill;
  ctx.fill();
  ctx.strokeStyle = border;
  ctx.lineWidth = 1;
  ctx.stroke();
}

/** A layout of exactly five entries; unknown widget ids become `null`. */
export function normalizeLayout<T extends string>(
  layout: unknown,
  validIds: readonly T[],
): (T | null)[] | null {
  if (!Array.isArray(layout)) return null;
  return Array.from({ length: 5 }, (_, i) => {
    const id = layout[i];
    return (validIds as readonly unknown[]).includes(id) ? (id as T) : null;
  });
}

export function sameLayout(a: readonly (string | null)[], b: readonly (string | null)[]): boolean {
  return a.length === b.length && a.every((id, i) => id === b[i]);
}
