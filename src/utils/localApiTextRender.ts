import { invoke } from '@tauri-apps/api/core';

import { readCurrentScreenConfigs } from '../composables/useScreenProfiles';
import { FONT_OPTIONS } from '../constants';
import type { LocalApiScreenTextPayload } from '../types/localApi';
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
