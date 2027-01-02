import { invoke } from '@tauri-apps/api/core';

import { readCurrentScreenConfigs } from '../composables/useScreenProfiles';
import { ASTROTOO_CANVAS_SIZE, DEVICE_FONTS, FONT_OPTIONS } from '../constants';
import type { AstroTooClockItem } from '../types/astrotoo';
import type { LocalApiScreenTextPayload } from '../types/localApi';
import type {
  McpRenderScreenPayload,
  McpRenderScreenResult,
  McpShape,
  McpStaticTextItem,
} from '../types/mcpServer';
import { sampleTextForDisp } from './astrotooRender';
import { countGifFrames, loadScreenImageAsset, SCREEN_SIZE } from './screenRender';

const PADDING = 6;
const MAX_AUTO_FONT_SIZE = 28;
const MIN_AUTO_FONT_SIZE = 10;
const LINE_HEIGHT_RATIO = 1.2;
const DEFAULT_SCRIM_ALPHA = 0.42;

function isHexColor(value: string): boolean {
  return /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(value.trim());
}

function gifDataUrlToBytes(dataUrl: string): Uint8Array | null {
  if (!dataUrl.startsWith('data:image/gif;base64,')) return null;
  const binary = atob(dataUrl.slice('data:image/gif;base64,'.length));
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function decodeImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Failed to decode background image'));
    img.src = src;
  });
}

function resolveFontFamily(font: number | string | undefined): string {
  if (typeof font === 'number') {
    return FONT_OPTIONS.find((f) => f.value === font)?.family ?? '"Segoe UI", Arial, sans-serif';
  }
  if (typeof font === 'string' && font.trim()) {
    const needle = font.trim().toLowerCase();
    const match = FONT_OPTIONS.find((f) => f.label.toLowerCase() === needle);
    return match ? match.family : font.trim();
  }
  return '"Segoe UI", Arial, sans-serif';
}

function drawCover(ctx: CanvasRenderingContext2D, img: HTMLImageElement): void {
  const scale = Math.max(SCREEN_SIZE / img.naturalWidth, SCREEN_SIZE / img.naturalHeight);
  const w = img.naturalWidth * scale;
  const h = img.naturalHeight * scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, (SCREEN_SIZE - w) / 2, (SCREEN_SIZE - h) / 2, w, h);
}

function wrapTextLines(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
): string[] {
  const paragraphs = text.replace(/\r\n/g, '\n').split('\n');
  const lines: string[] = [];

  for (const para of paragraphs) {
    if (!para) {
      lines.push('');
      continue;
    }
    const words = para.split(/\s+/).filter(Boolean);
    if (words.length === 0) {
      lines.push('');
      continue;
    }

    let current = '';
    for (const word of words) {
      const candidate = current ? `${current} ${word}` : word;
      if (ctx.measureText(candidate).width <= maxWidth) {
        current = candidate;
      } else {
        if (current) lines.push(current);
        if (ctx.measureText(word).width <= maxWidth) {
          current = word;
        } else {
          // Break single long word by characters so it stays within the screen.
          let chunk = '';
          for (const ch of word) {
            if (chunk && ctx.measureText(chunk + ch).width > maxWidth) {
              lines.push(chunk);
              chunk = ch;
            } else {
              chunk += ch;
            }
          }
          current = chunk;
        }
      }
    }
    if (current) lines.push(current);
  }

  return lines.length > 0 ? lines : [''];
}

function drawTextLayer(
  ctx: CanvasRenderingContext2D,
  payload: LocalApiScreenTextPayload,
  hasImageBg: boolean,
): void {
  const scrimAlpha =
    !hasImageBg || payload.scrim === false
      ? 0
      : typeof payload.scrim === 'number'
        ? Math.max(0, Math.min(1, payload.scrim))
        : DEFAULT_SCRIM_ALPHA;

  if (scrimAlpha > 0) {
    ctx.fillStyle = `rgba(0, 0, 0, ${scrimAlpha})`;
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
  }

  const family = resolveFontFamily(payload.font);
  const weight = payload.bold ? 'bold ' : '';
  const align = payload.align ?? 'center';
  const valign = payload.valign ?? 'middle';
  const maxWidth =
    payload.x !== undefined
      ? Math.max(16, align === 'left' ? SCREEN_SIZE - payload.x - PADDING : SCREEN_SIZE - PADDING * 2)
      : SCREEN_SIZE - PADDING * 2;
  const maxHeight = SCREEN_SIZE - PADDING * 2;

  let fontSize = MAX_AUTO_FONT_SIZE;
  let lines: string[] = [];

  if (typeof payload.font_size === 'number' && Number.isFinite(payload.font_size)) {
    fontSize = Math.max(6, Math.min(64, Math.round(payload.font_size)));
    ctx.font = `${weight}${fontSize}px ${family}`;
    lines = wrapTextLines(ctx, payload.text, maxWidth);
  } else {
    for (let size = MAX_AUTO_FONT_SIZE; size >= MIN_AUTO_FONT_SIZE; size -= 2) {
      ctx.font = `${weight}${size}px ${family}`;
      const wrapped = wrapTextLines(ctx, payload.text, maxWidth);
      const totalH = wrapped.length * size * LINE_HEIGHT_RATIO;
      const maxLineW = Math.max(0, ...wrapped.map((l) => ctx.measureText(l).width));
      fontSize = size;
      lines = wrapped;
      if (totalH <= maxHeight && maxLineW <= maxWidth) {
        break;
      }
    }
  }

  const lineHeight = fontSize * LINE_HEIGHT_RATIO;
  const blockHeight = lines.length * lineHeight;

  const drawX =
    payload.x !== undefined
      ? payload.x
      : align === 'left'
        ? PADDING
        : align === 'right'
          ? SCREEN_SIZE - PADDING
          : SCREEN_SIZE / 2;

  let startY: number;
  if (payload.y !== undefined) {
    startY = payload.y;
  } else if (valign === 'top') {
    startY = PADDING;
  } else if (valign === 'bottom') {
    startY = SCREEN_SIZE - PADDING - blockHeight;
  } else {
    startY = (SCREEN_SIZE - blockHeight) / 2;
  }

  ctx.font = `${weight}${fontSize}px ${family}`;
  ctx.fillStyle = payload.color?.trim() || '#FFFFFF';
  ctx.textAlign = align;
  ctx.textBaseline = 'top';

  for (let i = 0; i < lines.length; i++) {
    ctx.fillText(lines[i], drawX, Math.round(startY + i * lineHeight));
  }
}

interface ResolvedBackground {
  kind: 'solid' | 'image' | 'animated';
  color?: string;
  img?: HTMLImageElement;
  gifDataUrl?: string;
}

async function resolveBackground(payload: LocalApiScreenTextPayload): Promise<ResolvedBackground> {
  const bg = payload.background?.trim();
  const fallbackColor = payload.background_color?.trim() || '#000000';

  if (!bg) {
    return { kind: 'solid', color: fallbackColor };
  }
  if (isHexColor(bg)) {
    return { kind: 'solid', color: bg };
  }
  if (bg.toLowerCase() === 'current') {
    const configs = readCurrentScreenConfigs(payload.device_ip);
    const imgCfg = configs[payload.screen_index]?.image;
    if (!imgCfg) {
      return { kind: 'solid', color: fallbackColor };
    }
    const asset = await loadScreenImageAsset(imgCfg);
    if (asset.gifFrames > 1) {
      return { kind: 'animated', gifDataUrl: asset.dataUrl };
    }
    return { kind: 'image', img: asset.img };
  }

  let dataUrl: string;
  if (bg.startsWith('http://') || bg.startsWith('https://')) {
    dataUrl = await invoke<string>('fetch_image_base64', { url: bg });
  } else if (bg.startsWith('data:image/')) {
    dataUrl = bg;
  } else {
    throw new Error(`Unsupported background value: ${bg}`);
  }

  const gifBytes = gifDataUrlToBytes(dataUrl);
  if (gifBytes && countGifFrames(gifBytes) > 1) {
    return { kind: 'animated', gifDataUrl: dataUrl };
  }
  return { kind: 'image', img: await decodeImage(dataUrl) };
}

/**
 * Renders text (with optional solid/image/current/GIF background) on a 128 × 128
 * canvas and uploads it to the Times Gate screen via the existing Rust commands.
 */
export async function renderAndSendApiText(payload: LocalApiScreenTextPayload): Promise<void> {
  const bg = await resolveBackground(payload);

  if (bg.kind === 'animated' && bg.gifDataUrl) {
    const overlayCanvas = document.createElement('canvas');
    overlayCanvas.width = SCREEN_SIZE;
    overlayCanvas.height = SCREEN_SIZE;
    const ctx = overlayCanvas.getContext('2d');
    if (!ctx) throw new Error('Canvas 2D is not available');
    drawTextLayer(ctx, payload, true);
    await invoke('upload_animated_image', {
      ipAddress: payload.device_ip,
      screenIndex: payload.screen_index,
      data: bg.gifDataUrl,
      overlay: overlayCanvas.toDataURL('image/png'),
    });
    return;
  }

  const canvas = document.createElement('canvas');
  canvas.width = SCREEN_SIZE;
  canvas.height = SCREEN_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas 2D is not available');

  if (bg.kind === 'image' && bg.img) {
    ctx.fillStyle = '#000000';
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
    drawCover(ctx, bg.img);
    drawTextLayer(ctx, payload, true);
  } else {
    ctx.fillStyle = bg.color || '#000000';
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
    drawTextLayer(ctx, payload, false);
  }

  await invoke('upload_image_data', {
    ipAddress: payload.device_ip,
    screenIndex: payload.screen_index,
    data: canvas.toDataURL('image/png'),
  });
}

function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const radius = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  if (radius <= 0) {
    ctx.rect(x, y, w, h);
    return;
  }
  ctx.moveTo(x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.arcTo(x + w, y, x + w, y + radius, radius);
  ctx.lineTo(x + w, y + h - radius);
  ctx.arcTo(x + w, y + h, x + w - radius, y + h, radius);
  ctx.lineTo(x + radius, y + h);
  ctx.arcTo(x, y + h, x, y + h - radius, radius);
  ctx.lineTo(x, y + radius);
  ctx.arcTo(x, y, x + radius, y, radius);
  ctx.closePath();
}

function drawShapes(
  ctx: CanvasRenderingContext2D,
  shapes: McpShape[],
  canvasSize: number,
): void {
  for (const shape of shapes) {
    ctx.save();
    if (typeof shape.opacity === 'number' && Number.isFinite(shape.opacity)) {
      ctx.globalAlpha = Math.max(0, Math.min(1, shape.opacity));
    }
    switch (shape.type) {
      case 'rect': {
        drawRoundedRectPath(ctx, shape.x, shape.y, shape.width, shape.height, shape.radius ?? 0);
        if (shape.fill) {
          ctx.fillStyle = shape.fill;
          ctx.fill();
        }
        if (shape.stroke) {
          ctx.strokeStyle = shape.stroke;
          ctx.lineWidth = Math.max(1, shape.stroke_width ?? 1);
          ctx.stroke();
        }
        break;
      }
      case 'line': {
        ctx.beginPath();
        ctx.moveTo(shape.x1, shape.y1);
        ctx.lineTo(shape.x2, shape.y2);
        ctx.strokeStyle = shape.color;
        ctx.lineWidth = Math.max(1, shape.width ?? 1);
        ctx.stroke();
        break;
      }
      case 'circle': {
        ctx.beginPath();
        ctx.arc(shape.cx, shape.cy, Math.max(0, shape.radius), 0, Math.PI * 2);
        if (shape.fill) {
          ctx.fillStyle = shape.fill;
          ctx.fill();
        }
        if (shape.stroke) {
          ctx.strokeStyle = shape.stroke;
          ctx.lineWidth = Math.max(1, shape.stroke_width ?? 1);
          ctx.stroke();
        }
        break;
      }
      case 'progress_bar': {
        const max = shape.max && shape.max > 0 ? shape.max : 100;
        const ratio = Math.max(0, Math.min(1, shape.value / max));
        const r = shape.radius ?? Math.min(shape.height / 2, 4);
        if (shape.track) {
          drawRoundedRectPath(ctx, shape.x, shape.y, shape.width, shape.height, r);
          ctx.fillStyle = shape.track;
          ctx.fill();
        }
        const fillW = shape.width * ratio;
        if (fillW > 0.5) {
          drawRoundedRectPath(ctx, shape.x, shape.y, fillW, shape.height, r);
          ctx.fillStyle = shape.fill;
          ctx.fill();
        }
        break;
      }
      case 'gradient': {
        const x = shape.x ?? 0;
        const y = shape.y ?? 0;
        const w = shape.width ?? canvasSize;
        const h = shape.height ?? canvasSize;
        const dir = shape.direction ?? 'vertical';
        const grad =
          dir === 'horizontal'
            ? ctx.createLinearGradient(x, y, x + w, y)
            : dir === 'diagonal'
              ? ctx.createLinearGradient(x, y, x + w, y + h)
              : ctx.createLinearGradient(x, y, x, y + h);
        grad.addColorStop(0, shape.from);
        grad.addColorStop(1, shape.to);
        drawRoundedRectPath(ctx, x, y, w, h, shape.radius ?? 0);
        ctx.fillStyle = grad;
        ctx.fill();
        break;
      }
    }
    ctx.restore();
  }
}

function drawCoverSized(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  canvasSize: number,
): void {
  const scale = Math.max(canvasSize / img.naturalWidth, canvasSize / img.naturalHeight);
  const w = img.naturalWidth * scale;
  const h = img.naturalHeight * scale;
  ctx.imageSmoothingQuality = canvasSize >= 128 ? 'high' : 'medium';
  ctx.drawImage(img, (canvasSize - w) / 2, (canvasSize - h) / 2, w, h);
}

function drawStaticItemSized(
  ctx: CanvasRenderingContext2D,
  item: McpStaticTextItem,
  index: number,
  canvasSize: number,
  useAutoLayout: boolean,
  scrim: boolean | number | undefined,
  hasImageBg: boolean,
): void {
  const pad = Math.max(2, Math.round(canvasSize * 0.045));
  if (useAutoLayout) {
    const scrimAlpha =
      !hasImageBg || scrim === false
        ? 0
        : typeof scrim === 'number'
          ? Math.max(0, Math.min(1, scrim))
          : DEFAULT_SCRIM_ALPHA;
    if (scrimAlpha > 0) {
      ctx.fillStyle = `rgba(0, 0, 0, ${scrimAlpha})`;
      ctx.fillRect(0, 0, canvasSize, canvasSize);
    }

    const family = resolveFontFamily(item.font ?? undefined);
    const weight = item.bold ? 'bold ' : '';
    const align = item.align ?? 'center';
    const valign = item.valign ?? 'middle';
    const maxWidth = Math.max(8, canvasSize - pad * 2);
    const maxHeight = Math.max(8, canvasSize - pad * 2);
    let fontSize = Math.max(6, Math.round(canvasSize * 0.22));
    let lines: string[] = [];

    if (typeof item.font_size === 'number' && Number.isFinite(item.font_size)) {
      fontSize = Math.max(4, Math.min(280, Math.round(item.font_size)));
      ctx.font = `${weight}${fontSize}px ${family}`;
      lines = wrapTextLines(ctx, item.text, maxWidth);
    } else {
      const minSize = canvasSize <= 32 ? 6 : 10;
      const step = canvasSize <= 32 ? 1 : 2;
      for (let size = fontSize; size >= minSize; size -= step) {
        ctx.font = `${weight}${size}px ${family}`;
        const wrapped = wrapTextLines(ctx, item.text, maxWidth);
        const totalH = wrapped.length * size * LINE_HEIGHT_RATIO;
        const maxLineW = Math.max(0, ...wrapped.map((l) => ctx.measureText(l).width));
        fontSize = size;
        lines = wrapped;
        if (totalH <= maxHeight && maxLineW <= maxWidth) break;
      }
    }

    const lineHeight = fontSize * LINE_HEIGHT_RATIO;
    const blockHeight = lines.length * lineHeight;
    const drawX =
      align === 'left' ? pad : align === 'right' ? canvasSize - pad : canvasSize / 2;
    const startY =
      valign === 'top'
        ? pad
        : valign === 'bottom'
          ? canvasSize - pad - blockHeight
          : (canvasSize - blockHeight) / 2;

    ctx.save();
    ctx.font = `${weight}${fontSize}px ${family}`;
    ctx.fillStyle = item.color?.trim() || '#FFFFFF';
    ctx.textAlign = align;
    ctx.textBaseline = 'top';
    for (let i = 0; i < lines.length; i++) {
      ctx.fillText(lines[i], drawX, Math.round(startY + i * lineHeight));
    }
    ctx.restore();
    return;
  }

  const family = resolveFontFamily(item.font ?? undefined);
  const weight = item.bold ? 'bold ' : '';
  const defaultSize = Math.max(7, Math.round(canvasSize * 0.125));
  const fontSize =
    typeof item.font_size === 'number' && Number.isFinite(item.font_size)
      ? Math.max(4, Math.min(280, Math.round(item.font_size)))
      : defaultSize;
  const align = item.align ?? 'left';
  const drawX =
    item.x !== undefined && item.x !== null
      ? item.x
      : align === 'center'
        ? canvasSize / 2
        : align === 'right'
          ? canvasSize - pad
          : pad;
  const drawY =
    item.y !== undefined && item.y !== null
      ? item.y
      : pad + index * Math.ceil(fontSize * LINE_HEIGHT_RATIO);

  ctx.save();
  ctx.font = `${weight}${fontSize}px ${family}`;
  ctx.fillStyle = item.color?.trim() || '#FFFFFF';
  ctx.textAlign = align;
  ctx.textBaseline = 'top';
  ctx.fillText(item.text, drawX, drawY);
  ctx.restore();
}

function drawPreviewOverlays(
  ctx: CanvasRenderingContext2D,
  payload: McpRenderScreenPayload,
): void {
  const values = payload.live_rendered_values ?? {};
  for (const lt of payload.live_texts) {
    const def = DEVICE_FONTS.find((f) => f.value === lt.font);
    const size = def?.previewSize ?? 10;
    const text = lt.template.replace(/\{([a-z0-9_]+)\}/g, (m, k: string) => values[k] ?? m);
    ctx.save();
    ctx.font = `bold ${size}px Verdana, sans-serif`;
    ctx.fillStyle = lt.color || '#FFFFFF';
    ctx.textAlign = 'left';
    ctx.textBaseline = 'top';
    ctx.fillText(text, lt.x, lt.y);
    ctx.restore();
  }

  const items: AstroTooClockItem[] = payload.astrotoo_items ?? [];
  if (items.length > 0 && payload.canvas_size === ASTROTOO_CANVAS_SIZE) {
    for (const item of items) {
      const sample = sampleTextForDisp(item);
      const size = Math.max(12, item.size || 36);
      const align: CanvasTextAlign =
        item.alig === 4 ? 'left' : item.alig === 5 ? 'right' : 'center';
      const tx =
        align === 'left' ? item.x : align === 'right' ? item.x + item.w : item.x + item.w / 2;
      ctx.save();
      ctx.globalAlpha = Math.max(0, Math.min(1, (item.transp ?? 100) / 100));
      ctx.font = `700 ${size}px "Segoe UI", Arial, sans-serif`;
      ctx.fillStyle = item.color_1 || '#FFFFFF';
      ctx.textAlign = align;
      ctx.textBaseline = 'middle';
      ctx.fillText(sample, tx, item.y + item.h / 2);
      ctx.restore();
    }
  }
}

function makeDownscaledPreview(source: HTMLCanvasElement, maxSide = 240): string {
  if (source.width <= maxSide && source.height <= maxSide) {
    return source.toDataURL('image/png');
  }
  const scale = Math.min(maxSide / source.width, maxSide / source.height);
  const w = Math.max(1, Math.round(source.width * scale));
  const h = Math.max(1, Math.round(source.height * scale));
  const preview = document.createElement('canvas');
  preview.width = w;
  preview.height = h;
  const pctx = preview.getContext('2d');
  if (!pctx) return source.toDataURL('image/png');
  pctx.imageSmoothingQuality = 'high';
  pctx.drawImage(source, 0, 0, w, h);
  return preview.toDataURL('image/png');
}

/**
 * Renders an MCP screen composition (background, vector shapes, static texts,
 * and preview-only live/AstroToo overlays) at any device canvas size.
 * Returns raw PNG/GIF/overlay data URLs plus a downscaled preview for the AI agent.
 */
export async function renderMcpScreen(
  payload: McpRenderScreenPayload,
): Promise<McpRenderScreenResult> {
  const size = Math.max(16, Math.min(ASTROTOO_CANVAS_SIZE, Math.round(payload.canvas_size || 128)));
  const bg = await resolveBackground({
    device_ip: payload.device_ip,
    screen_index: payload.screen_index,
    text: '',
    background: payload.background,
  });

  const hasStatic = payload.static_texts.length > 0;
  const hasShapes = payload.shapes.length > 0;
  const useAutoLayout =
    payload.static_texts.length === 1 &&
    payload.live_texts.length === 0 &&
    !hasShapes &&
    (payload.static_texts[0].x === undefined || payload.static_texts[0].x === null) &&
    (payload.static_texts[0].y === undefined || payload.static_texts[0].y === null);

  const drawLayer = (ctx: CanvasRenderingContext2D, hasImageBg: boolean) => {
    if (!useAutoLayout && hasImageBg && (hasStatic || hasShapes)) {
      const scrimAlpha =
        payload.scrim === false
          ? 0
          : typeof payload.scrim === 'number'
            ? Math.max(0, Math.min(1, payload.scrim))
            : DEFAULT_SCRIM_ALPHA;
      if (scrimAlpha > 0) {
        ctx.fillStyle = `rgba(0, 0, 0, ${scrimAlpha})`;
        ctx.fillRect(0, 0, size, size);
      }
    }
    if (hasShapes) drawShapes(ctx, payload.shapes, size);
    for (let i = 0; i < payload.static_texts.length; i++) {
      drawStaticItemSized(ctx, payload.static_texts[i], i, size, useAutoLayout, payload.scrim, hasImageBg);
    }
  };

  if (bg.kind === 'animated' && bg.gifDataUrl) {
    let overlayUrl: string | null = null;
    if (hasStatic || hasShapes) {
      const ov = document.createElement('canvas');
      ov.width = size;
      ov.height = size;
      const octx = ov.getContext('2d');
      if (!octx) throw new Error('Canvas 2D is not available');
      drawLayer(octx, true);
      overlayUrl = ov.toDataURL('image/png');
    }
    let previewUrl: string | null = null;
    if (payload.include_preview !== false) {
      const img = await decodeImage(bg.gifDataUrl);
      const pv = document.createElement('canvas');
      pv.width = size;
      pv.height = size;
      const pctx = pv.getContext('2d');
      if (pctx) {
        pctx.fillStyle = '#000000';
        pctx.fillRect(0, 0, size, size);
        drawCoverSized(pctx, img, size);
        drawLayer(pctx, true);
        drawPreviewOverlays(pctx, payload);
        previewUrl = makeDownscaledPreview(pv);
      }
    }
    return {
      animated_gif_data_url: bg.gifDataUrl,
      overlay_png_data_url: overlayUrl,
      preview_png_data_url: previewUrl,
    };
  }

  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas 2D is not available');

  if (bg.kind === 'image' && bg.img) {
    ctx.fillStyle = '#000000';
    ctx.fillRect(0, 0, size, size);
    drawCoverSized(ctx, bg.img, size);
    drawLayer(ctx, true);
  } else {
    ctx.fillStyle = bg.color || '#000000';
    ctx.fillRect(0, 0, size, size);
    drawLayer(ctx, false);
  }
  const pngDataUrl = canvas.toDataURL('image/png');

  let previewUrl: string | null = null;
  if (payload.include_preview !== false) {
    if (payload.live_texts.length > 0 || (payload.astrotoo_items?.length ?? 0) > 0) {
      const pv = document.createElement('canvas');
      pv.width = size;
      pv.height = size;
      const pctx = pv.getContext('2d');
      if (pctx) {
        pctx.drawImage(canvas, 0, 0);
        drawPreviewOverlays(pctx, payload);
        previewUrl = makeDownscaledPreview(pv);
      }
    } else {
      previewUrl = makeDownscaledPreview(canvas);
    }
  }

  return {
    png_data_url: pngDataUrl,
    preview_png_data_url: previewUrl,
  };
}
