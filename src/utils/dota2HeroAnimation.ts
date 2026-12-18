import { encodeDota2HeroGif, fetchDota2HeroVideo, getCachedHeroGif } from '../api/dota2';
import { SCREEN_SIZE } from './screenRender';

/**
 * Turns Valve's Dota 2 animated hero render (`.webm` with alpha) into a cached
 * 128 × 128 looping GIF suitable for the Times Gate hero screen.
 *
 * The `.webm` is fetched by Rust (Steam CDN's CORS policy restricts canvas
 * reads), decoded in an offscreen `<video>`, cropped around the hero's upper
 * body using the alpha bounding box, composited with the hero screen's dark
 * gradient / fade / name label, and encoded + cached on disk by Rust.
 * Returns `null` when the hero has no video or decoding fails, so callers fall
 * back to the still PNG portrait.
 */

const PORTRAIT_HEIGHT = 82;
const LABEL_FONT = '"Segoe UI", Verdana, sans-serif';
const TARGET_FPS = 10;
const MAX_HERO_FRAMES = 30;
const MIN_HERO_FRAMES = 8;
const MAX_CLIP_SECONDS = 6;
const VIDEO_LOAD_TIMEOUT_MS = 10_000;
const SEEK_TIMEOUT_MS = 2_000;

interface CropRect {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
}

const memoryCache = new Map<string, Promise<string | null>>();

function shortHeroName(hero: string): string {
  return hero.trim().replace(/^npc_dota_hero_/, '');
}

function waitForEvent(target: EventTarget, event: string, timeoutMs: number): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = window.setTimeout(() => {
      cleanup();
      reject(new Error(`Timed out waiting for ${event}`));
    }, timeoutMs);
    const onOk = () => {
      cleanup();
      resolve();
    };
    const onErr = () => {
      cleanup();
      reject(new Error(`Media error while waiting for ${event}`));
    };
    const cleanup = () => {
      window.clearTimeout(timer);
      target.removeEventListener(event, onOk);
      target.removeEventListener('error', onErr);
    };
    target.addEventListener(event, onOk, { once: true });
    target.addEventListener('error', onErr, { once: true });
  });
}

async function seekVideo(video: HTMLVideoElement, time: number): Promise<void> {
  if (Math.abs(video.currentTime - time) < 0.005) return;
  const seeking = waitForEvent(video, 'seeked', SEEK_TIMEOUT_MS);
  video.currentTime = time;
  await seeking;
}

/**
 * Finds a portrait crop around the hero's head and upper body using the alpha
 * channel of the first frame. Falls back to a top-biased cover crop for opaque videos.
 */
function computePortraitCrop(video: HTMLVideoElement): CropRect {
  const vw = video.videoWidth;
  const vh = video.videoHeight;
  const targetAspect = SCREEN_SIZE / PORTRAIT_HEIGHT;

  const probeSize = 64;
  const probe = document.createElement('canvas');
  probe.width = probeSize;
  probe.height = probeSize;
  const pctx = probe.getContext('2d', { willReadFrequently: true });

  if (pctx) {
    pctx.clearRect(0, 0, probeSize, probeSize);
    pctx.drawImage(video, 0, 0, probeSize, probeSize);
    const { data } = pctx.getImageData(0, 0, probeSize, probeSize);

    let minX = probeSize;
    let maxX = -1;
    let minY = probeSize;
    let maxY = -1;
    let transparentPixels = 0;

    for (let y = 0; y < probeSize; y++) {
      for (let x = 0; x < probeSize; x++) {
        const alpha = data[(y * probeSize + x) * 4 + 3];
        if (alpha > 24) {
          if (x < minX) minX = x;
          if (x > maxX) maxX = x;
          if (y < minY) minY = y;
          if (y > maxY) maxY = y;
        } else {
          transparentPixels++;
        }
      }
    }

    const hasAlpha = transparentPixels > probeSize * probeSize * 0.05 && maxX > minX && maxY > minY;
    if (hasAlpha) {
      const nMinX = minX / probeSize;
      const nMaxX = (maxX + 1) / probeSize;
      const nMinY = minY / probeSize;
      const nMaxY = (maxY + 1) / probeSize;
      const contentH = nMaxY - nMinY;
      const centerX = (nMinX + nMaxX) / 2;

      // Show the top ~68% of the hero (head, shoulders, torso) with a small headroom margin.
      let srcH = Math.min(1, Math.max(0.35, contentH * 0.68));
      let srcW = srcH * targetAspect;
      if (srcW > 1) {
        srcW = 1;
        srcH = 1 / targetAspect;
      }
      const srcX = Math.max(0, Math.min(1 - srcW, centerX - srcW / 2));
      const srcY = Math.max(0, Math.min(1 - srcH, nMinY - contentH * 0.04));

      return {
        sx: srcX * vw,
        sy: srcY * vh,
        sw: srcW * vw,
        sh: srcH * vh,
      };
    }
  }

  // Opaque fallback: cover into 128 × 82, biased toward the top so heads stay in frame.
  const scale = Math.max(SCREEN_SIZE / vw, PORTRAIT_HEIGHT / vh);
  const sw = SCREEN_SIZE / scale;
  const sh = PORTRAIT_HEIGHT / scale;
  return {
    sx: (vw - sw) / 2,
    sy: Math.max(0, (vh - sh) * 0.2),
    sw,
    sh,
  };
}

/** Draws the dark HP / MP bar tracks on the bottom of the hero screen. */
export function drawHeroVitalsTracks(ctx: CanvasRenderingContext2D): void {
  const drawTrack = (y: number, fill: string, border: string) => {
    ctx.fillStyle = fill;
    ctx.fillRect(5, y, 118, 14);
    ctx.strokeStyle = border;
    ctx.lineWidth = 1;
    ctx.strokeRect(5.5, y + 0.5, 117, 13);
  };
  drawTrack(95, '#0E2212', '#2D5F37');
  drawTrack(112, '#0E182C', '#2D4B73');
}

function drawHeroFrame(
  ctx: CanvasRenderingContext2D,
  video: HTMLVideoElement,
  crop: CropRect,
  heroName: string,
) {
  // Base vertical gradient.
  const bg = ctx.createLinearGradient(0, 0, 0, SCREEN_SIZE);
  bg.addColorStop(0, '#1A1F2B');
  bg.addColorStop(1, '#07090D');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);

  // Subtle backdrop glow so dark heroes stand out cleanly on the LCD.
  const glow = ctx.createRadialGradient(64, 34, 4, 64, 38, 62);
  glow.addColorStop(0, 'rgba(92, 124, 184, 0.38)');
  glow.addColorStop(1, 'rgba(7, 9, 13, 0)');
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, SCREEN_SIZE, PORTRAIT_HEIGHT);

  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(video, crop.sx, crop.sy, crop.sw, crop.sh, 0, 0, SCREEN_SIZE, PORTRAIT_HEIGHT);

  // Fade the portrait into the live value area.
  const fade = ctx.createLinearGradient(0, 50, 0, 84);
  fade.addColorStop(0, 'rgba(7,9,13,0)');
  fade.addColorStop(1, 'rgba(7,9,13,1)');
  ctx.fillStyle = fade;
  ctx.fillRect(0, 50, SCREEN_SIZE, 34);
  ctx.fillStyle = '#07090D';
  ctx.fillRect(0, 84, SCREEN_SIZE, SCREEN_SIZE - 84);

  if (heroName) {
    ctx.save();
    ctx.shadowColor = 'rgba(0,0,0,0.9)';
    ctx.shadowBlur = 3;
    ctx.font = `bold 12px ${LABEL_FONT}`;
    ctx.fillStyle = '#FFFFFF';
    ctx.textAlign = 'left';
    ctx.textBaseline = 'top';
    ctx.fillText(heroName.toUpperCase(), 6, 64);
    ctx.restore();
  }

  drawHeroVitalsTracks(ctx);
}

async function buildHeroPortraitGif(hero: string, heroName: string): Promise<string | null> {
  const cached = await getCachedHeroGif(hero);
  if (cached) return cached;

  const bytes = await fetchDota2HeroVideo(hero);
  if (!bytes || bytes.byteLength === 0) return null;

  const blobUrl = URL.createObjectURL(new Blob([bytes], { type: 'video/webm' }));
  const video = document.createElement('video');
  video.muted = true;
  video.playsInline = true;
  video.preload = 'auto';

  try {
    const loaded = waitForEvent(video, 'loadeddata', VIDEO_LOAD_TIMEOUT_MS);
    video.src = blobUrl;
    video.load();
    await loaded;

    if (!video.videoWidth || !video.videoHeight) return null;

    const rawDuration = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 2.5;
    const duration = Math.min(rawDuration, MAX_CLIP_SECONDS);
    const frameCount = Math.min(
      MAX_HERO_FRAMES,
      Math.max(MIN_HERO_FRAMES, Math.round(duration * TARGET_FPS)),
    );
    // GIF delays are in 10 ms units; round to the nearest 10 ms.
    const delayMs = Math.max(60, Math.min(150, Math.round((duration * 1000) / frameCount / 10) * 10));

    const crop = computePortraitCrop(video);
    const canvas = document.createElement('canvas');
    canvas.width = SCREEN_SIZE;
    canvas.height = SCREEN_SIZE;
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;

    const frames: string[] = [];
    for (let i = 0; i < frameCount; i++) {
      const t = Math.min(Math.max(0, duration - 0.02), (i / frameCount) * duration);
      await seekVideo(video, t);
      drawHeroFrame(ctx, video, crop, heroName);
      frames.push(canvas.toDataURL('image/png'));
    }

    if (frames.length < 2) return null;
    return await encodeDota2HeroGif(hero, frames, delayMs);
  } finally {
    video.pause();
    video.removeAttribute('src');
    video.load();
    URL.revokeObjectURL(blobUrl);
  }
}

/**
 * Returns a `data:image/gif;base64,...` animated portrait for `hero`, or `null`
 * if no animation is available (caller falls back to the static PNG portrait).
 * Cached in memory for the session and on disk by Rust across restarts.
 */
export function loadHeroPortraitGif(hero: string, heroName: string): Promise<string | null> {
  const key = shortHeroName(hero);
  if (!key) return Promise.resolve(null);

  let pending = memoryCache.get(key);
  if (!pending) {
    pending = buildHeroPortraitGif(hero, heroName).catch((err) => {
      console.warn(`[Dota 2] Animated portrait unavailable for ${key}, falling back to PNG:`, err);
      return null;
    });
    memoryCache.set(key, pending);
  }
  return pending;
}
