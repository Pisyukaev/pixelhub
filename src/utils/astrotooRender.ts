import { ASTROTOO_CANVAS_SIZE, ASTROTOO_DISP_PRESETS } from '../constants';
import type { AstroTooClockItem, SavedAstroTooWatchface } from '../types/astrotoo';
import type { ScreenImage } from '../types/screen';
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

export function drawAstroTooItems(
  ctx: CanvasRenderingContext2D,
  items: AstroTooClockItem[],
  now = new Date(),
  selectedIndex: number | null = null,
) {
  const ordered = items
    .map((item, idx) => ({ item, idx }))
    .sort((a, b) => a.item.hier - b.item.hier || a.idx - b.idx);

  for (const { item, idx } of ordered) {
    const label = sampleTextForDisp(item, now);
    const alpha = Math.max(0, Math.min(1, item.transp / 100));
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

  drawAstroTooItems(ctx, wf.items, new Date(), null);
  const webp = canvas.toDataURL('image/webp', 0.9);
  if (webp.startsWith('data:image/webp;base64,')) return webp;
  return canvas.toDataURL('image/jpeg', 0.9);
}
