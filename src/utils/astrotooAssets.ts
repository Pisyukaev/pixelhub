import { invoke } from '@tauri-apps/api/core';
import { readFile } from '@tauri-apps/plugin-fs';

import { ASTROTOO_IMAGE_SLOTS } from '../constants';
import type { AstroTooClockItem } from '../types/astrotoo';
import type { ScreenImage } from '../types/screen';

const DIVM_MIME = 'application/x-divoom-jpeg-gif';
const MAX_PREVIEW_FRAMES = 120;
const DEFAULT_DELAY_MS = 100;

/** Verified asset-backed `disp` IDs supported by AstroToo's firmware slot table. */
export const ASTROTOO_ASSET_DISP_IDS = new Set<number>([
  13, 18, 45, 46, 47, 48,
  55, 57, 58, 59, 60, 61, 62, 63, 64, 66, 67, 68, 69, 70, 71, 72, 73, 74,
  78, 79, 81, 85, 89, 93, 98, 105, 107, 108, 124, 125, 126, 127, 128, 129, 130,
  131, 132, 171, 172, 173, 174, 175, 182, 206, 207, 208, 209, 210, 211, 212,
  217, 218, 233, 234, 240, 260, 310, 348, 349, 350, 352, 359, 364,
  390, 391, 447,
]);

export const ASTROTOO_POINTER_DISP_IDS = new Set<number>([131, 132, 233]);
export const ASTROTOO_ROTATING_DISP_IDS = new Set<number>([348, 349, 350, 352]);

export function isAstroTooAssetDisp(disp: number): boolean {
  return ASTROTOO_ASSET_DISP_IDS.has(disp);
}

export function isAstroTooPointerDisp(disp: number): boolean {
  return ASTROTOO_POINTER_DISP_IDS.has(disp);
}

export function isAstroTooRotatingDisp(disp: number): boolean {
  return ASTROTOO_ROTATING_DISP_IDS.has(disp);
}

/** Picks the first unused general-purpose image/animation `disp` slot, falling back to `13`. */
export function pickNextImageSlotDisp(items: Pick<AstroTooClockItem, 'disp'>[]): number {
  const used = new Set(items.map((it) => it.disp));
  for (const slot of ASTROTOO_IMAGE_SLOTS) {
    if (!used.has(slot)) return slot;
  }
  return ASTROTOO_IMAGE_SLOTS[0];
}

export type AstroTooAssetFormat = 'gif' | 'webp' | 'divm' | 'png' | 'jpeg' | 'bmp' | 'unknown';

export interface AstroTooAssetFrame {
  source: CanvasImageSource;
  delayMs: number;
}

export interface LoadedAstroTooAsset {
  dataUrl: string;
  format: AstroTooAssetFormat;
  width: number;
  height: number;
  frameCount: number;
  sizeBytes: number;
  frames: AstroTooAssetFrame[];
}

export function assetCacheKey(image: ScreenImage): string {
  return `${image.type}:${image.source}`;
}

function readAscii(bytes: Uint8Array, start: number, len: number): string {
  let out = '';
  for (let i = 0; i < len && start + i < bytes.length; i++) {
    out += String.fromCharCode(bytes[start + i]);
  }
  return out;
}

function readU16Le(bytes: Uint8Array, offset: number): number {
  return (bytes[offset] ?? 0) | ((bytes[offset + 1] ?? 0) << 8);
}

function readU32Le(bytes: Uint8Array, offset: number): number {
  return (
    ((bytes[offset] ?? 0) |
      ((bytes[offset + 1] ?? 0) << 8) |
      ((bytes[offset + 2] ?? 0) << 16) |
      ((bytes[offset + 3] ?? 0) << 24)) >>>
    0
  );
}

export function isDivmBytes(bytes: Uint8Array): boolean {
  return bytes.length >= 8 && readAscii(bytes, 0, 4) === 'DIVM';
}

export function sniffAstroTooAssetFormat(bytes: Uint8Array): AstroTooAssetFormat {
  if (isDivmBytes(bytes)) return 'divm';
  if (bytes.length >= 6) {
    const sig6 = readAscii(bytes, 0, 6);
    if (sig6 === 'GIF87a' || sig6 === 'GIF89a') return 'gif';
  }
  if (bytes.length >= 12 && readAscii(bytes, 0, 4) === 'RIFF' && readAscii(bytes, 8, 4) === 'WEBP') {
    return 'webp';
  }
  if (bytes.length >= 4 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return 'png';
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'jpeg';
  }
  if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
    return 'bmp';
  }
  return 'unknown';
}

function formatToMime(format: AstroTooAssetFormat): string {
  switch (format) {
    case 'divm': return DIVM_MIME;
    case 'gif': return 'image/gif';
    case 'webp': return 'image/webp';
    case 'png': return 'image/png';
    case 'jpeg': return 'image/jpeg';
    case 'bmp': return 'image/bmp';
    default: return 'application/octet-stream';
  }
}

export function countWebpFrames(bytes: Uint8Array): number {
  if (bytes.length < 12 || readAscii(bytes, 0, 4) !== 'RIFF' || readAscii(bytes, 8, 4) !== 'WEBP') {
    return 0;
  }
  let pos = 12;
  let anmfCount = 0;
  while (pos + 8 <= bytes.length) {
    const tag = readAscii(bytes, pos, 4);
    const size = readU32Le(bytes, pos + 4);
    if (tag === 'ANMF') anmfCount += 1;
    const step = 8 + size + (size & 1);
    if (step <= 8 || pos + step > bytes.length) break;
    pos += step;
  }
  return anmfCount > 0 ? anmfCount : 1;
}

export interface ParsedDivm {
  frameCount: number;
  frameDelayMs: number;
  frames: { bytes: Uint8Array; mime: string }[];
}

export function parseDivmContainer(bytes: Uint8Array): ParsedDivm | null {
  if (!isDivmBytes(bytes)) return null;
  const frameCount = readU16Le(bytes, 4);
  const rawDelay = readU16Le(bytes, 6);
  const frameDelayMs = rawDelay >= 20 ? Math.min(rawDelay, 10_000) : DEFAULT_DELAY_MS;
  const dataStart = 8 + frameCount * 4;
  if (frameCount <= 0 || frameCount > 2000 || dataStart > bytes.length) return null;

  const dataLen = bytes.length - dataStart;
  const offsets: number[] = [];
  for (let i = 0; i < frameCount; i++) {
    offsets.push(readU32Le(bytes, 8 + i * 4));
  }
  offsets.push(dataLen);

  const frames: { bytes: Uint8Array; mime: string }[] = [];
  for (let i = 0; i < frameCount; i++) {
    const start = offsets[i];
    const end = offsets[i + 1];
    if (start > end || end > dataLen || start === end) return null;
    const slice = bytes.subarray(dataStart + start, dataStart + end);
    const mime = formatToMime(sniffAstroTooAssetFormat(slice));
    frames.push({ bytes: slice, mime });
  }
  return { frameCount, frameDelayMs, frames };
}

function bytesToDataUrl(bytes: Uint8Array, mime: string): string {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return `data:${mime};base64,${btoa(binary)}`;
}

function dataUrlToBytes(dataUrl: string): Uint8Array {
  const idx = dataUrl.indexOf(';base64,');
  const b64 = idx >= 0 ? dataUrl.slice(idx + 8) : dataUrl;
  const binary = atob(b64.trim());
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function decodeHtmlImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Failed to decode image'));
    img.src = src;
  });
}

type ImageDecoderCtor = new (init: { data: BufferSource; type: string }) => {
  tracks: { ready: Promise<void>; selectedTrack: { frameCount: number } | null };
  decode(options: { frameIndex: number }): Promise<{ image: VideoFrame & { duration?: number | null } }>;
  close(): void;
};

async function decodeFramesWithImageDecoder(
  bytes: Uint8Array,
  mime: string,
): Promise<AstroTooAssetFrame[]> {
  const Ctor = (globalThis as { ImageDecoder?: ImageDecoderCtor }).ImageDecoder;
  if (!Ctor || (mime !== 'image/gif' && mime !== 'image/webp')) return [];

  let decoder: InstanceType<ImageDecoderCtor> | null = null;
  const frames: AstroTooAssetFrame[] = [];
  try {
    const copy = bytes.slice();
    decoder = new Ctor({ data: copy.buffer, type: mime });
    await decoder.tracks.ready;
    const rawCount = decoder.tracks.selectedTrack?.frameCount ?? 1;
    if (!Number.isFinite(rawCount) || rawCount <= 1) return [];
    const total = Math.floor(rawCount);
    const limit = Math.min(total, MAX_PREVIEW_FRAMES);
    const step = total / limit;
    for (let i = 0; i < limit; i++) {
      const frameIndex = Math.min(total - 1, Math.floor(i * step));
      const decoded = await decoder.decode({ frameIndex });
      const vf = decoded.image;
      try {
        const bitmap = await createImageBitmap(vf);
        const durUs = typeof vf.duration === 'number' && vf.duration > 0 ? vf.duration : DEFAULT_DELAY_MS * 1000;
        const delayMs = Math.max(20, Math.min(10_000, Math.round((durUs / 1000) * step)));
        frames.push({ source: bitmap, delayMs });
      } finally {
        vf.close();
      }
    }
    return frames;
  } catch {
    for (const f of frames) {
      if ('close' in f.source && typeof f.source.close === 'function') {
        f.source.close();
      }
    }
    return [];
  } finally {
    try {
      decoder?.close();
    } catch {
      // ignore
    }
  }
}

async function decodeDivmFrames(parsed: ParsedDivm): Promise<AstroTooAssetFrame[]> {
  const limit = Math.min(parsed.frames.length, MAX_PREVIEW_FRAMES);
  const step = parsed.frames.length / limit;
  const frames: AstroTooAssetFrame[] = [];
  for (let i = 0; i < limit; i++) {
    const idx = Math.min(parsed.frames.length - 1, Math.floor(i * step));
    const frame = parsed.frames[idx];
    const blob = new Blob([frame.bytes.slice()], { type: frame.mime });
    const bitmap = await createImageBitmap(blob);
    const delayMs = Math.max(20, Math.min(10_000, Math.round(parsed.frameDelayMs * step)));
    frames.push({ source: bitmap, delayMs });
  }
  return frames;
}

async function fetchAssetBytes(image: ScreenImage): Promise<{ bytes: Uint8Array; dataUrl: string }> {
  if (image.type === 'stored') {
    const dataUrl = await invoke<string>('read_stored_image', { name: image.source });
    return { bytes: dataUrlToBytes(dataUrl), dataUrl };
  }
  if (image.type === 'local') {
    const bytes = await readFile(image.source);
    const format = sniffAstroTooAssetFormat(bytes);
    return { bytes, dataUrl: bytesToDataUrl(bytes, formatToMime(format)) };
  }
  const dataUrl = await invoke<string>('fetch_image_base64', { url: image.source });
  return { bytes: dataUrlToBytes(dataUrl), dataUrl };
}

const assetCache = new Map<string, Promise<LoadedAstroTooAsset>>();

/** Loads and decodes an AstroToo element image or animation (cached per source). */
export function loadAstroTooAsset(image: ScreenImage): Promise<LoadedAstroTooAsset> {
  const key = assetCacheKey(image);
  let promise = assetCache.get(key);
  if (!promise) {
    promise = (async (): Promise<LoadedAstroTooAsset> => {
      const { bytes, dataUrl: rawDataUrl } = await fetchAssetBytes(image);
      const format = sniffAstroTooAssetFormat(bytes);
      const mime = formatToMime(format);
      const dataUrl = format === 'divm' && !rawDataUrl.startsWith(`data:${DIVM_MIME};base64,`)
        ? bytesToDataUrl(bytes, DIVM_MIME)
        : rawDataUrl;

      if (format === 'divm') {
        const parsed = parseDivmContainer(bytes);
        if (!parsed) throw new Error('Invalid DIVM animation file');
        const frames = await decodeDivmFrames(parsed);
        const first = frames[0]?.source as ImageBitmap | undefined;
        return {
          dataUrl,
          format,
          width: first?.width ?? 0,
          height: first?.height ?? 0,
          frameCount: parsed.frameCount,
          sizeBytes: bytes.byteLength,
          frames,
        };
      }

      const decodedFrames = await decodeFramesWithImageDecoder(bytes, mime);
      if (decodedFrames.length > 0) {
        const first = decodedFrames[0].source as ImageBitmap;
        return {
          dataUrl,
          format,
          width: first.width,
          height: first.height,
          frameCount: format === 'webp' ? Math.max(decodedFrames.length, countWebpFrames(bytes)) : decodedFrames.length,
          sizeBytes: bytes.byteLength,
          frames: decodedFrames,
        };
      }

      const img = await decodeHtmlImage(dataUrl);
      const webpCount = format === 'webp' ? countWebpFrames(bytes) : 1;
      return {
        dataUrl,
        format,
        width: img.naturalWidth,
        height: img.naturalHeight,
        frameCount: webpCount,
        sizeBytes: bytes.byteLength,
        frames: [{ source: img, delayMs: DEFAULT_DELAY_MS }],
      };
    })();
    promise.catch(() => assetCache.delete(key));
    assetCache.set(key, promise);
  }
  return promise;
}

/** Selects the frame to display at `elapsedMs` using per-frame delays. */
export function getAssetFrameAt(frames: AstroTooAssetFrame[], elapsedMs: number): CanvasImageSource | null {
  if (frames.length === 0) return null;
  if (frames.length === 1) return frames[0].source;
  let total = 0;
  for (const f of frames) total += Math.max(20, f.delayMs);
  if (total <= 0) return frames[0].source;
  let t = ((elapsedMs % total) + total) % total;
  for (const f of frames) {
    const d = Math.max(20, f.delayMs);
    if (t < d) return f.source;
    t -= d;
  }
  return frames[frames.length - 1].source;
}

/** Formats a byte size concisely for UI badges. */
export function formatAssetSize(bytes: number): string {
  if (bytes < 1024) return `${Math.max(0, Math.round(bytes))} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}
