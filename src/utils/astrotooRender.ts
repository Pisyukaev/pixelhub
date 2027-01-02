import { ASTROTOO_CANVAS_SIZE, ASTROTOO_DISP_PRESETS } from '../constants';
import type { AstroTooClockItem, SavedAstroTooWatchface } from '../types/astrotoo';
import type { ScreenImage } from '../types/screen';
import {
  getAssetFrameAt,
  isAstroTooAssetDisp,
  isAstroTooPointerDisp,
  isAstroTooRotatingDisp,
  loadAstroTooAsset,
  type LoadedAstroTooAsset,
} from './astrotooAssets';
import { loadScreenImage } from './screenRender';

function drawCover480(ctx: CanvasRenderingContext2D, img: HTMLImageElement) {
  const size = ASTROTOO_CANVAS_SIZE;
  const scale = Math.max(size / img.naturalWidth, size / img.naturalHeight);
  const w = img.naturalWidth * scale;
  const h = img.naturalHeight * scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, (size - w) / 2, (size - h) / 2, w, h);
}

const WEEK_SHORT = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT'];
const WEEK_LONG = ['SUNDAY', 'MONDAY', 'TUESDAY', 'WEDNESDAY', 'THURSDAY', 'FRIDAY', 'SATURDAY'];
const MON_SHORT = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC'];

const pad2 = (n: number) => String(n).padStart(2, '0');

/** Returns readable preview text for an AstroToo `disp` element. */
export function sampleTextForDisp(item: Pick<AstroTooClockItem, 'disp' | 'info'>, now = new Date()): string {
  const hh = pad2(now.getHours());
  const mm = pad2(now.getMinutes());
  const ss = pad2(now.getSeconds());
  const yyyy = String(now.getFullYear());
  const mon = pad2(now.getMonth() + 1);
  const dd = pad2(now.getDate());
  const h12 = pad2(now.getHours() % 12 || 12);

  switch (item.disp) {
    case 1:
      return ss;
    case 2:
      return mm;
    case 3:
      return hh;
    case 4:
      return `${hh}:${mm}`;
    case 5:
      return `${hh}:${mm}:${ss}`;
    case 6:
      return WEEK_SHORT[now.getDay()];
    case 7:
      return yyyy;
    case 8:
      return dd;
    case 9:
      return mon;
    case 15:
      return now.getHours() >= 12 ? 'PM' : 'AM';
    case 27:
      return MON_SHORT[now.getMonth()];
    case 31:
      return WEEK_LONG[now.getDay()];
    case 39:
      return `${MON_SHORT[now.getMonth()]}.${dd}`;
    case 49:
      return item.info.trim() || 'Hello';
    case 153:
      return `${yyyy}-${mon}-${dd}`;
    case 193:
      return `${mon}-${dd}-${yyyy}`;
    case 259:
      return `${WEEK_SHORT[now.getDay()]} ${mon}/${dd}`;
    case 310:
      return `${h12}:${mm}`;
    default: {
      const preset = ASTROTOO_DISP_PRESETS.find((p) => p.disp === item.disp);
      return preset ? preset.sample : `#${item.disp}`;
    }
  }
}

function pointerDegree(disp: number, now: Date): number {
  const s = now.getSeconds() + now.getMilliseconds() / 1000;
  const m = now.getMinutes() + s / 60;
  const h = (now.getHours() % 12) + m / 60;
  if (disp === 131) return h * 30;
  if (disp === 132) return m * 6;
  if (disp === 233) return s * 6;
  return 0;
}

function drawAssetPlaceholder(ctx: CanvasRenderingContext2D, item: AstroTooClockItem) {
  const w = Math.max(12, item.w);
  const h = Math.max(12, item.h);
  ctx.save();
  ctx.fillStyle = 'rgba(124, 124, 240, 0.14)';
  ctx.fillRect(item.x, item.y, w, h);
  ctx.strokeStyle = 'rgba(124, 124, 240, 0.72)';
  ctx.lineWidth = 2;
  ctx.setLineDash([6, 4]);
  ctx.strokeRect(item.x + 1, item.y + 1, Math.max(2, w - 2), Math.max(2, h - 2));
  ctx.setLineDash([]);
  ctx.fillStyle = '#d4d8ff';
  ctx.font = `600 ${Math.max(11, Math.min(20, Math.floor(Math.min(w, h) * 0.2)))}px system-ui, sans-serif`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(`IMG #${item.disp}`, item.x + w / 2, item.y + h / 2);
  const addr = item.image_addr?.trim();
  if (addr && h >= 44) {
    const base = addr.split(/[\\/]/).pop() || addr;
    ctx.fillStyle = 'rgba(212, 216, 255, 0.78)';
    ctx.font = '11px monospace';
    ctx.fillText(base.slice(0, 20), item.x + w / 2, item.y + h - 12);
  }
  ctx.restore();
}

export function drawAstroTooItems(
  ctx: CanvasRenderingContext2D,
  items: AstroTooClockItem[],
  now = new Date(),
  selectedIndex: number | null = null,
  assetsByIndex?: Map<number, LoadedAstroTooAsset>,
  elapsedMs = 0,
) {
  const ordered = items
    .map((item, idx) => ({ item, idx }))
    .sort((a, b) => a.item.hier - b.item.hier || a.idx - b.idx);

  for (const { item, idx } of ordered) {
    const asset = assetsByIndex?.get(idx);
    const alpha = Math.max(0, Math.min(1, item.transp / 100));

    if (asset) {
      const frame = getAssetFrameAt(asset.frames, elapsedMs);
      if (frame) {
        ctx.save();
        ctx.globalAlpha = alpha;
        const cx = item.x + item.w / 2;
        const cy = item.y + item.h / 2;
        let angleDeg = item.angle || 0;
        if (isAstroTooPointerDisp(item.disp)) {
          angleDeg = pointerDegree(item.disp, now);
        } else if (isAstroTooRotatingDisp(item.disp)) {
          angleDeg = (elapsedMs / 1000) * 36;
        }
        ctx.imageSmoothingQuality = 'high';
        if (angleDeg) {
          ctx.translate(cx, cy);
          ctx.rotate((angleDeg * Math.PI) / 180);
          ctx.drawImage(frame, -item.w / 2, -item.h / 2, item.w, item.h);
        } else {
          ctx.drawImage(frame, item.x, item.y, item.w, item.h);
        }
        ctx.restore();
      }
    } else if (isAstroTooAssetDisp(item.disp)) {
      ctx.save();
      ctx.globalAlpha = alpha;
      drawAssetPlaceholder(ctx, item);
      ctx.restore();
    } else {
      const label = sampleTextForDisp(item, now);
      ctx.save();
      ctx.globalAlpha = alpha;

      const fontSize = Math.max(10, Math.min(260, item.size || 64));
      ctx.font = `600 ${fontSize}px "Segoe UI", system-ui, -apple-system, sans-serif`;
      ctx.fillStyle = item.color_1 || '#ffffff';
      ctx.textBaseline = 'middle';

      let drawX = item.x + item.w / 2;
      if (item.alig === 4) {
        ctx.textAlign = 'left';
        drawX = item.x + 2;
      } else if (item.alig === 5) {
        ctx.textAlign = 'right';
        drawX = item.x + item.w - 2;
      } else {
        ctx.textAlign = 'center';
        drawX = item.x + item.w / 2;
      }
      const drawY = item.y + item.h / 2;

      if (item.angle) {
        ctx.translate(item.x + item.w / 2, item.y + item.h / 2);
        ctx.rotate((item.angle * Math.PI) / 180);
        ctx.translate(-(item.x + item.w / 2), -(item.y + item.h / 2));
      }

      ctx.beginPath();
      ctx.rect(item.x, item.y, item.w, item.h);
      ctx.clip();
      ctx.fillText(label, drawX, drawY);
      ctx.restore();
    }

    if (selectedIndex === idx) {
      ctx.save();
      ctx.strokeStyle = '#7c7cf0';
      ctx.lineWidth = 2;
      ctx.setLineDash([8, 5]);
      ctx.strokeRect(item.x + 1, item.y + 1, Math.max(2, item.w - 2), Math.max(2, item.h - 2));
      ctx.setLineDash([]);
      ctx.fillStyle = '#7c7cf0';
      ctx.fillRect(item.x - 2, item.y - 2, 8, 8);
      ctx.fillRect(item.x + item.w - 6, item.y + item.h - 6, 8, 8);
      ctx.restore();
    }
  }
}

/** Renders the 480×480 background (color + optional image) to a PNG data URL. */
export async function renderAstroTooBackground(
  backgroundColor: string,
  backgroundImage?: ScreenImage,
): Promise<string> {
  const canvas = document.createElement('canvas');
  canvas.width = ASTROTOO_CANVAS_SIZE;
  canvas.height = ASTROTOO_CANVAS_SIZE;
  const ctx = canvas.getContext('2d')!;

  ctx.fillStyle = backgroundColor || '#0f1219';
  ctx.fillRect(0, 0, ASTROTOO_CANVAS_SIZE, ASTROTOO_CANVAS_SIZE);

  if (backgroundImage) {
    const img = await loadScreenImage(backgroundImage);
    drawCover480(ctx, img);
  }

  return canvas.toDataURL('image/png');
}

/** Renders a 480×480 composite preview (background + items) for optional cloud upload. */
export async function renderAstroTooAppPreview(wf: SavedAstroTooWatchface): Promise<string> {
  const canvas = document.createElement('canvas');
  canvas.width = ASTROTOO_CANVAS_SIZE;
  canvas.height = ASTROTOO_CANVAS_SIZE;
  const ctx = canvas.getContext('2d')!;

  ctx.fillStyle = wf.backgroundColor || '#0f1219';
  ctx.fillRect(0, 0, ASTROTOO_CANVAS_SIZE, ASTROTOO_CANVAS_SIZE);

  if (wf.backgroundImage) {
    try {
      const img = await loadScreenImage(wf.backgroundImage);
      drawCover480(ctx, img);
    } catch {
      // Fallback to solid background color if the image cannot be loaded.
    }
  }

  const assetsByIndex = new Map<number, LoadedAstroTooAsset>();
  await Promise.all(
    wf.items.map(async (item, idx) => {
      if (!item.localAsset) return;
      try {
        assetsByIndex.set(idx, await loadAstroTooAsset(item.localAsset));
      } catch {
        // Ignore broken element asset when rendering preview.
      }
    }),
  );

  drawAstroTooItems(ctx, wf.items, new Date(), null, assetsByIndex, 0);
  const webp = canvas.toDataURL('image/webp', 0.9);
  if (webp.startsWith('data:image/webp;base64,')) return webp;
  return canvas.toDataURL('image/jpeg', 0.9);
}
