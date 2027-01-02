import { invoke } from '@tauri-apps/api/core';
import { readFile } from '@tauri-apps/plugin-fs';

import {
  ASSISTANT_VALUES,
  CS2_VALUES,
  DEFAULT_DEVICE_FONT,
  DEFAULT_TEXT_ALIGNMENT,
  DEFAULT_TEXT_FONT,
  DEFAULT_TEXT_SIZE,
  DEVICE_FONTS,
  DOTA2_VALUES,
  FONT_OPTIONS,
  LIVE_TEXT_HEIGHT,
  LIVE_VALUES,
  MEDIA_VALUES,
  TEXT_ALIGNMENT_OPTIONS,
  TEXT_IDS,
} from '../constants';
import type { ScreenConfig, ScreenConfigs, ScreenImage, TextElement } from '../types/screen';

/**
 * A Times Gate screen is composed here (image + texts on a 128 × 128 canvas)
 * and sent as one picture with `upload_image_data` → Draw/SendHttpGif. The
 * editor preview shows the same rendered picture.
 *
 * Live texts (with `{cpu}`-style placeholders) are the exception: re-sending
 * the picture on every change makes the screen flash "loading...", so the
 * picture without them becomes a static background and the device draws and
 * updates the values itself (`send_live_screen`, src-tauri/src/live_screen.rs).
 * The preview draws them with sample values in an approximate font.
 */
export const SCREEN_SIZE = 128;
/** Maximum GIF frames sent to the device (matches `MAX_GIF_FRAMES` in Rust). */
export const MAX_GIF_FRAMES = 60;

const PLACEHOLDER = /\{([a-z0-9_]+)\}/g;
const SAMPLES = new Map(
  [...LIVE_VALUES, ...DOTA2_VALUES, ...CS2_VALUES, ...MEDIA_VALUES, ...ASSISTANT_VALUES].map((v) => [
    v.key,
    v.sample,
  ]),
);

/** True if the text has at least one known placeholder such as `{cpu}`. */
export function isLiveText(text: Pick<TextElement, 'content'>): boolean {
  return [...text.content.matchAll(PLACEHOLDER)].some((m) => SAMPLES.has(m[1]));
}

/**
 * The text as the preview shows it: placeholders replaced by `values` (e.g.
 * the current game), or else by sample values.
 */
export function fillSamples(content: string, values?: Record<string, string>): string {
  return content.replace(PLACEHOLDER, (match, key: string) =>
    values?.[key] ?? SAMPLES.get(key) ?? match);
}

export function deviceFont(font: number | undefined): number {
  return DEVICE_FONTS.some((f) => f.value === font) ? (font as number) : DEFAULT_DEVICE_FONT;
}

export function textFont(font: number | undefined): number {
  return FONT_OPTIONS.some((f) => f.value === font) ? (font as number) : DEFAULT_TEXT_FONT;
}

/** Older configs used 0 (scroll) and 4 (left); both are drawn as left. */
export function textAlignment(alignment: number | undefined): number {
  return TEXT_ALIGNMENT_OPTIONS.some((a) => a.value === alignment)
    ? (alignment as number)
    : DEFAULT_TEXT_ALIGNMENT;
}

export function textSize(text: Pick<TextElement, 'fontSize'>): number {
  return text.fontSize ?? DEFAULT_TEXT_SIZE;
}

export function textFontFamily(font: number | undefined): string {
  return FONT_OPTIONS.find((f) => f.value === textFont(font))?.family ?? 'sans-serif';
}

/** Height of a text's box: the font size plus room for descenders (a device line for live texts). */
export function textBoxHeight(text: Pick<TextElement, 'fontSize' | 'content'>): number {
  if (isLiveText(text)) return LIVE_TEXT_HEIGHT;
  return Math.ceil(textSize(text) * 1.25);
}

export interface LoadedScreenImage {
  img: HTMLImageElement;
  /** `data:<mime>;base64,...` URL, used for animated GIF preview and Rust uploads. */
  dataUrl: string;
  /** Number of image frames if the file is a GIF, otherwise 0. */
  gifFrames: number;
}

const imageCache = new Map<string, Promise<LoadedScreenImage>>();

function sniffMime(bytes: Uint8Array): string {
  if (bytes.length >= 6 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x38) {
    return 'image/gif';
  }
  if (bytes.length >= 4 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return 'image/png';
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image/jpeg';
  }
  if (bytes.length >= 12 && bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46) {
    return 'image/webp';
  }
  if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
    return 'image/bmp';
  }
  return 'application/octet-stream';
}

function bytesToDataUrl(bytes: Uint8Array): string {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return `data:${sniffMime(bytes)};base64,${btoa(binary)}`;
}

function gifDataUrlToBytes(dataUrl: string): Uint8Array | null {
  if (!dataUrl.startsWith('data:image/gif;base64,')) return null;
  const binary = atob(dataUrl.slice('data:image/gif;base64,'.length));
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/** Counts image frames in a GIF binary; returns 0 for non-GIF bytes. */
export function countGifFrames(bytes: Uint8Array): number {
  if (
    bytes.length < 13 ||
    bytes[0] !== 0x47 || bytes[1] !== 0x49 || bytes[2] !== 0x46 || bytes[3] !== 0x38
  ) {
    return 0;
  }
  let pos = 13;
  const packed = bytes[10];
  if (packed & 0x80) pos += 3 * (1 << ((packed & 0x07) + 1));

  const skipSubBlocks = () => {
    while (pos < bytes.length) {
      const len = bytes[pos++];
      if (len === 0) break;
      pos += len;
    }
  };

  let frames = 0;
  while (pos < bytes.length) {
    const block = bytes[pos++];
    if (block === 0x2c) {
      frames++;
      if (pos + 9 > bytes.length) break;
      const imgPacked = bytes[pos + 8];
      pos += 9;
      if (imgPacked & 0x80) pos += 3 * (1 << ((imgPacked & 0x07) + 1));
      pos += 1; // LZW minimum code size
      skipSubBlocks();
    } else if (block === 0x21) {
      pos += 1; // extension label
      skipSubBlocks();
    } else if (block === 0x3b) {
      break;
    } else {
      break;
    }
  }
  return frames;
}

async function imageSource(image: ScreenImage): Promise<{ dataUrl: string; gifFrames: number }> {
  if (image.type === 'stored') {
    const dataUrl = await invoke<string>('read_stored_image', { name: image.source });
    const gifBytes = gifDataUrlToBytes(dataUrl);
    return { dataUrl, gifFrames: gifBytes ? countGifFrames(gifBytes) : 0 };
  }
  if (image.type === 'local') {
    let bytes: Uint8Array;
    try {
      bytes = await readFile(image.source);
    } catch (e) {
      throw new Error(`${image.source}: ${e instanceof Error ? e.message : String(e)}`);
    }
    return { dataUrl: bytesToDataUrl(bytes), gifFrames: countGifFrames(bytes) };
  }
  // Fetched by Rust: a cross-origin <img> would taint the canvas and block export.
  const dataUrl = await invoke<string>('fetch_image_base64', { url: image.source });
  const gifBytes = gifDataUrlToBytes(dataUrl);
  return { dataUrl, gifFrames: gifBytes ? countGifFrames(gifBytes) : 0 };
}

function decodeImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Failed to decode image'));
    img.src = src;
  });
}

/** Loads (once per source) the image and metadata of a screen. Failed loads are retried next time. */
export function loadScreenImageAsset(image: ScreenImage): Promise<LoadedScreenImage> {
  const key = `${image.type}:${image.source}`;
  let promise = imageCache.get(key);
  if (!promise) {
    promise = imageSource(image).then(async ({ dataUrl, gifFrames }) => ({
      img: await decodeImage(dataUrl),
      dataUrl,
      gifFrames,
    }));
    promise.catch(() => imageCache.delete(key));
    imageCache.set(key, promise);
  }
  return promise;
}

/** Loads (once per source) the image of a screen. Failed loads are retried next time. */
export async function loadScreenImage(image: ScreenImage): Promise<HTMLImageElement> {
  return (await loadScreenImageAsset(image)).img;
}

/** Draws like CSS `object-fit: cover`: fills the screen, crops the overflow. */
function drawCover(ctx: CanvasRenderingContext2D, img: HTMLImageElement) {
  const scale = Math.max(SCREEN_SIZE / img.naturalWidth, SCREEN_SIZE / img.naturalHeight);
  const w = img.naturalWidth * scale;
  const h = img.naturalHeight * scale;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, (SCREEN_SIZE - w) / 2, (SCREEN_SIZE - h) / 2, w, h);
}

/**
 * Where a text sits: `x` is its anchor, like point text in an image editor.
 * Left-aligned text starts at x, centered text is centered on x, right-aligned
 * text ends at x. Live texts are always left-aligned: the device ignores
 * `align` for them (see utils/dota2Screens.ts). Only the screen's edges cut text.
 */
export function textAnchorAlign(text: Pick<TextElement, 'content' | 'alignment'>): number {
  return isLiveText(text) ? 1 : textAlignment(text.alignment);
}

/**
 * Older configs placed a text in an area (`x`, `textWidth`) and aligned it
 * there; this turns such a text into the anchor form above, drawn the same way.
 */
export function normalizeText(text: TextElement): TextElement {
  if (text.textWidth === undefined) return text;
  const { textWidth, ...rest } = text;
  const align = textAnchorAlign(text);
  const x = align === 2 ? text.x + textWidth / 2 : align === 3 ? text.x + textWidth : text.x;
  return { ...rest, x: Math.round(x) };
}

export function normalizeConfig<T extends Pick<ScreenConfig, 'texts'> & Partial<Pick<ScreenConfig, 'textIds'>>>(
  config: T,
): T {
  const needsTextWidth = config.texts.some((t) => t.textWidth !== undefined);
  const needsIdFix =
    config.texts.some((t) => t.id <= 0) ||
    (config.textIds?.some((id) => id <= 0) ?? false);
  if (!needsTextWidth && !needsIdFix) return config;

  let texts = needsTextWidth ? config.texts.map(normalizeText) : config.texts;
  let textIds = config.textIds;

  if (needsIdFix) {
    const used = new Set(texts.filter((t) => t.id > 0).map((t) => t.id));
    texts = texts.map((t) => {
      if (t.id > 0) return t;
      const nextId = TEXT_IDS.find((id) => !used.has(id)) ?? Math.max(0, ...used) + 1;
      used.add(nextId);
      return { ...t, id: nextId };
    });
    if (textIds) {
      textIds = [...new Set(textIds.filter((id) => id > 0 && !used.has(id)))].sort((a, b) => a - b);
    }
  }

  return textIds !== undefined ? { ...config, texts, textIds } : { ...config, texts };
}

/** How a text is drawn: the canvas font, the shown string and its anchor. */
function textLayout(source: TextElement, values?: Record<string, string>) {
  const text = normalizeText(source);
  let content = text.content;
  let font: string;
  if (isLiveText(text)) {
    const deviceFontDef = DEVICE_FONTS.find((f) => f.value === deviceFont(text.deviceFont));
    font = `bold ${deviceFontDef?.previewSize ?? 10}px Verdana, sans-serif`;
    content = fillSamples(content, values);
    if (deviceFontDef?.chars) content = [...content].filter((c) => deviceFontDef.chars!.includes(c)).join('');
  } else {
    font = `${textSize(text)}px ${textFontFamily(text.font)}`;
  }
  const align = textAnchorAlign(text);
  const canvasAlign: CanvasTextAlign = align === 2 ? 'center' : align === 3 ? 'right' : 'left';
  return { font, content, canvasAlign, anchorX: text.x, y: text.y };
}

const DOTA_BAR_SEGMENTS = 57;
const DOTA_BAR_WIDTH = 116;

function drawText(ctx: CanvasRenderingContext2D, text: TextElement, values?: Record<string, string>) {
  if (!text.content) return;
  const { font, content, canvasAlign, anchorX, y } = textLayout(text, values);
  // `{dota_hp_bar}` / `{dota_mana_bar}` / `{cs2_hp_bar}` / `{cs2_armor_bar}` expand to `|` glyphs
  // on the device (2 px each in font 4); draw a solid bar in the webview preview so proportions match.
  if (/^\{(?:dota_(?:hp|mana)|cs2_(?:hp|armor))_bar\}$/.test(text.content.trim())) {
    const filled = (content.match(/\|/g) ?? []).length;
    if (filled === 0) return;
    const width = Math.min(DOTA_BAR_WIDTH, Math.round((filled / DOTA_BAR_SEGMENTS) * DOTA_BAR_WIDTH));
    ctx.save();
    ctx.fillStyle = text.color || '#FFFFFF';
    ctx.fillRect(anchorX, y + 1, width, 12);
    ctx.restore();
    return;
  }
  ctx.save();
  ctx.font = font;
  ctx.fillStyle = text.color || '#FFFFFF';
  ctx.textBaseline = 'top';
  ctx.textAlign = canvasAlign;
  ctx.fillText(content, anchorX, y);
  ctx.restore();
}

let measureCtx: CanvasRenderingContext2D | null = null;

export interface TextBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The box a text is drawn in, in screen pixels; it may reach past the screen. */
export function textExtent(text: TextElement): TextBounds {
  measureCtx ??= document.createElement('canvas').getContext('2d');
  const { font, content, canvasAlign, anchorX, y } = textLayout(text);
  let width = 0;
  if (measureCtx) {
    measureCtx.font = font;
    width = Math.ceil(measureCtx.measureText(content).width);
  }
  width = Math.max(width, 6); // an empty or tiny text can still be grabbed
  const x = canvasAlign === 'center' ? anchorX - width / 2 : canvasAlign === 'right' ? anchorX - width : anchorX;
  return { x, y, width, height: textBoxHeight(text) };
}

/** `textExtent` cut to the screen: what the editor outlines. */
export function textBounds(text: TextElement): TextBounds {
  const e = textExtent(text);
  const x0 = Math.max(e.x, 0);
  const y0 = Math.max(e.y, 0);
  const x1 = Math.min(e.x + e.width, SCREEN_SIZE);
  const y1 = Math.min(e.y + e.height, SCREEN_SIZE);
  return { x: x0, y: y0, width: Math.max(x1 - x0, 1), height: Math.max(y1 - y0, 1) };
}

/** Moves the anchor for a new alignment so the text stays where it is drawn. */
export function realignText(text: TextElement, alignment: number): TextElement {
  const e = textExtent(text);
  const x = alignment === 2 ? e.x + e.width / 2 : alignment === 3 ? e.x + e.width : e.x;
  const anchor = Math.max(0, Math.min(SCREEN_SIZE - 1, Math.round(x)));
  return { ...normalizeText(text), alignment, x: anchor };
}

export interface RenderedScreen {
  /**
   * PNG data URL, 128 × 128. When `animatedGifUrl` is set, this is a
   * transparent overlay with only the texts (empty string if no texts).
   */
  dataUrl: string;
  /** Set when the screen has an animated GIF (> 1 frame); plays underneath `dataUrl`. */
  animatedGifUrl: string | null;
  /** Frame count of the GIF, or 0 for non-GIFs. */
  gifFrames: number;
  /** Set when the screen's image could not be loaded; the rest is still drawn. */
  imageError: string | null;
}

/**
 * Renders texts onto a transparent 128 × 128 PNG overlay (for compositing over
 * animated GIF frames in Rust or in `ScreenPreview.vue`). Returns `null` if no
 * texts are drawn.
 */
export function renderTextOverlay(
  texts: TextElement[],
  { liveTexts = true, values }: Pick<RenderOptions, 'liveTexts' | 'values'> = {},
): string | null {
  const toDraw = texts.filter((t) => t.content && (liveTexts || !isLiveText(t)));
  if (toDraw.length === 0) return null;

  const canvas = document.createElement('canvas');
  canvas.width = SCREEN_SIZE;
  canvas.height = SCREEN_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas 2D is not available');

  for (const text of toDraw) drawText(ctx, text, values);
  return canvas.toDataURL('image/png');
}

/**
 * Draws a screen's background on the 128 × 128 canvas in place of an image
 * (the game screens use it). It may throw; that is reported as `imageError`.
 */
export type ScreenPainter = (ctx: CanvasRenderingContext2D) => Promise<void> | void;

export interface RenderOptions {
  /** false leaves live texts out (the background the device draws them on). */
  liveTexts?: boolean;
  /** Values for live texts in the preview; samples are used for missing ones. */
  values?: Record<string, string>;
  paint?: ScreenPainter;
  /** Optional animated GIF background (`data:image/gif;base64,...`); `null` falls back to `paint`. */
  animatedBackground?: () => Promise<string | null>;
}

/**
 * Draws the screen. `liveTexts: false` leaves live texts out (the background
 * sent to the device, which draws them itself); the preview draws them with samples.
 */
export async function renderScreen(
  config: Pick<ScreenConfig, 'image' | 'texts'>,
  { liveTexts = true, values, paint, animatedBackground }: RenderOptions = {},
): Promise<RenderedScreen> {
  if (animatedBackground) {
    try {
      const gifUrl = await animatedBackground();
      if (gifUrl) {
        const gifBytes = gifDataUrlToBytes(gifUrl);
        return {
          dataUrl: renderTextOverlay(config.texts, { liveTexts, values }) ?? '',
          animatedGifUrl: gifUrl,
          gifFrames: gifBytes ? countGifFrames(gifBytes) : 2,
          imageError: null,
        };
      }
    } catch {
      // Fall through to `paint` (static portrait fallback).
    }
  }
  if (!paint && config.image) {
    try {
      const asset = await loadScreenImageAsset(config.image);
      if (asset.gifFrames > 1) {
        return {
          dataUrl: renderTextOverlay(config.texts, { liveTexts, values }) ?? '',
          animatedGifUrl: asset.dataUrl,
          gifFrames: asset.gifFrames,
          imageError: null,
        };
      }
    } catch (e) {
      // Fall through so the rest (black background + texts) is still drawn with the error.
      const canvas = document.createElement('canvas');
      canvas.width = SCREEN_SIZE;
      canvas.height = SCREEN_SIZE;
      const ctx = canvas.getContext('2d');
      if (!ctx) throw new Error('Canvas 2D is not available');
      ctx.fillStyle = '#000000';
      ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
      for (const text of config.texts) {
        if (liveTexts || !isLiveText(text)) drawText(ctx, text, values);
      }
      return {
        dataUrl: canvas.toDataURL('image/png'),
        animatedGifUrl: null,
        gifFrames: 0,
        imageError: e instanceof Error ? e.message : String(e),
      };
    }
  }

  const canvas = document.createElement('canvas');
  canvas.width = SCREEN_SIZE;
  canvas.height = SCREEN_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas 2D is not available');

  ctx.fillStyle = '#000000';
  ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);

  let imageError: string | null = null;
  let gifFrames = 0;
  try {
    if (paint) {
      ctx.save();
      await paint(ctx);
      ctx.restore();
    } else if (config.image) {
      const asset = await loadScreenImageAsset(config.image);
      gifFrames = asset.gifFrames;
      drawCover(ctx, asset.img);
    }
  } catch (e) {
    imageError = e instanceof Error ? e.message : String(e);
  }

  for (const text of config.texts) {
    if (liveTexts || !isLiveText(text)) drawText(ctx, text, values);
  }

  return { dataUrl: canvas.toDataURL('image/png'), animatedGifUrl: null, gifFrames, imageError };
}

function buildLiveTextPayload(live: TextElement[]) {
  // Fields inside a struct argument keep their Rust (snake_case) names.
  return live.map(normalizeText).map((text) => ({
    id: text.id,
    template: text.content,
    x: text.x,
    y: text.y,
    width: SCREEN_SIZE - text.x,
    font: deviceFont(text.deviceFont),
    color: (text.color || '#FFFFFF').toUpperCase(),
    align: 1,
  }));
}

/**
 * Renders a screen and sends it to the device: as one picture (or multi-frame
 * animation for animated GIFs), or, when it has live texts, as a background
 * plus values the device keeps updating. Throws if the image can't be loaded,
 * so a broken image never silently replaces the screen with black.
 */
export async function sendScreen(
  ipAddress: string,
  config: ScreenConfig,
  paint?: ScreenPainter,
  animatedBackground?: () => Promise<string | null>,
): Promise<void> {
  const live = config.texts.filter(isLiveText);

  if (animatedBackground) {
    const gifUrl = await animatedBackground();
    if (gifUrl) {
      const overlay = renderTextOverlay(config.texts, { liveTexts: false });
      if (live.length === 0) {
        await invoke('upload_animated_image', {
          ipAddress,
          screenIndex: config.screenIndex,
          data: gifUrl,
          overlay,
        });
        return;
      }
      await invoke('send_live_screen', {
        ipAddress,
        screenIndex: config.screenIndex,
        background: gifUrl,
        overlay,
        texts: buildLiveTextPayload(live),
      });
      return;
    }
  }

  if (!paint && config.image) {
    const asset = await loadScreenImageAsset(config.image);
    if (asset.gifFrames > 1) {
      const overlay = renderTextOverlay(config.texts, { liveTexts: false });
      if (live.length === 0) {
        await invoke('upload_animated_image', {
          ipAddress,
          screenIndex: config.screenIndex,
          data: asset.dataUrl,
          overlay,
        });
        return;
      }
      await invoke('send_live_screen', {
        ipAddress,
        screenIndex: config.screenIndex,
        background: asset.dataUrl,
        overlay,
        texts: buildLiveTextPayload(live),
      });
      return;
    }
  }

  const { dataUrl, imageError } = await renderScreen(config, {
    liveTexts: live.length === 0,
    paint,
  });
  if (imageError) throw new Error(imageError);

  if (live.length === 0) {
    await invoke('upload_image_data', {
      ipAddress,
      screenIndex: config.screenIndex,
      data: dataUrl,
    });
    return;
  }

  await invoke('send_live_screen', {
    ipAddress,
    screenIndex: config.screenIndex,
    background: dataUrl,
    texts: buildLiveTextPayload(live),
  });
}

/**
 * Returns the square canvas size for single-screen Pixoo/Ditoo devices, or
 * `null` for Times Gate (uses 128×128 `LcdArray`) and AstroToo (uses port 9000).
 */
export function pixooCanvasSize(deviceType?: string): number | null {
  if (!deviceType || deviceType === 'Times Gate' || deviceType === 'AstroToo') return null;
  if (deviceType === 'Pixoo 32' || deviceType === 'Pixoo Max' || deviceType === 'Pixoo Mini') return 32;
  if (
    deviceType === 'Pixoo 16' ||
    deviceType === 'Ditoo' ||
    deviceType === 'Ditoo Plus' ||
    deviceType === 'Ditoo Pro'
  ) {
    return 16;
  }
  return 64;
}

/**
 * Sends saved screen configs to a device. Empty screens are left alone so the
 * device keeps whatever dial it shows there. Pixoo/Ditoo devices send screen 0
 * via the RGB888 Pixoo command at their native canvas size.
 */
export async function sendConfigsToDevice(
  deviceIp: string,
  screenConfigs: ScreenConfigs,
  deviceType?: string,
): Promise<void> {
  const pixooSize = pixooCanvasSize(deviceType);
  if (pixooSize !== null) {
    const config = screenConfigs[0];
    if (!config || (!config.image && config.texts.length === 0)) return;
    try {
      if (config.image) {
        const asset = await loadScreenImageAsset(config.image);
        if (asset.gifFrames > 1) {
          await invoke('upload_pixoo_animated_image', {
            ipAddress: deviceIp,
            canvasSize: pixooSize,
            data: asset.dataUrl,
            overlay: null,
          });
          return;
        }
      }
      const { dataUrl, imageError } = await renderScreen(config, { liveTexts: true });
      if (imageError) throw new Error(imageError);
      await invoke('upload_pixoo_image_data', {
        ipAddress: deviceIp,
        canvasSize: pixooSize,
        data: dataUrl,
      });
    } catch (error) {
      console.error(`Error sending Pixoo screen to ${deviceIp}:`, error);
    }
    return;
  }

  for (let i = 0; i < 5; i++) {
    const config = screenConfigs[i];
    if (!config || (!config.image && config.texts.length === 0)) continue;

    try {
      await sendScreen(deviceIp, { ...config, screenIndex: i });
    } catch (error) {
      console.error(`Error sending screen ${i} to ${deviceIp}:`, error);
    }
  }
}
