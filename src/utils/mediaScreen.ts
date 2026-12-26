import type { MediaPlaybackStatus, MediaSessionInfo } from '../types/media';
import type { TextElement } from '../types/screen';
import {
  drawCoverInto,
  type GameScreen,
  LABEL_FONT,
  live,
  roundRect,
} from './gameScreenCanvas';
import { SCREEN_SIZE, type ScreenPainter } from './screenRender';

/**
 * Builds the 128 × 128 "Now playing" screen from a Windows media session (#43).
 *
 * - Cover art fills the screen (or a dark vinyl/note fallback when absent).
 * - A translucent top-left pill holds the live `{media_status}` placeholder
 *   (`PLAYING` / `PAUSED`), so pause/resume updates on the device without
 *   re-sending the background picture.
 * - When `showText` is enabled, a dark bottom scrim holds title and artist:
 *   pure printable ASCII uses live placeholders (`{media_title}` /
 *   `{media_artist}` / `{media_app}`), while non-ASCII (e.g. Cyrillic) is drawn
 *   directly on the canvas because Times Gate bitmap fonts only render ASCII.
 */

const ASCII_PRINTABLE = /^[\x20-\x7E]*$/;

export function isDeviceAscii(text: string): boolean {
  return ASCII_PRINTABLE.test(text);
}

export function mediaStatusLabel(status: MediaPlaybackStatus): string {
  switch (status) {
    case 'playing':
    case 'changing':
      return 'PLAYING';
    case 'paused':
      return 'PAUSED';
    case 'stopped':
      return 'STOPPED';
    default:
      return '--';
  }
}

export function truncateCanvasText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
): string {
  if (ctx.measureText(text).width <= maxWidth) return text;
  const ellipsis = '…';
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    const candidate = `${text.slice(0, mid).trimEnd()}${ellipsis}`;
    if (ctx.measureText(candidate).width <= maxWidth) lo = mid;
    else hi = mid - 1;
  }
  return `${text.slice(0, lo).trimEnd()}${ellipsis}`;
}

export function loadDataUrlImage(dataUrl: string): Promise<HTMLImageElement | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = dataUrl;
  });
}

function drawFallbackCover(ctx: CanvasRenderingContext2D) {
  const grad = ctx.createLinearGradient(0, 0, SCREEN_SIZE, SCREEN_SIZE);
  grad.addColorStop(0, '#1B2238');
  grad.addColorStop(0.55, '#261D3E');
  grad.addColorStop(1, '#101421');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);

  // Subtle vinyl disc silhouette centered slightly above the bottom scrim.
  const cx = SCREEN_SIZE / 2;
  const cy = 50;
  ctx.save();
  ctx.beginPath();
  ctx.arc(cx, cy, 34, 0, Math.PI * 2);
  ctx.fillStyle = 'rgba(10, 12, 20, 0.72)';
  ctx.fill();
  ctx.strokeStyle = 'rgba(167, 139, 250, 0.28)';
  ctx.lineWidth = 1.5;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(cx, cy, 22, 0, Math.PI * 2);
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.08)';
  ctx.lineWidth = 1;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(cx, cy, 11, 0, Math.PI * 2);
  ctx.fillStyle = '#4F46E5';
  ctx.fill();

  ctx.beginPath();
  ctx.arc(cx, cy, 3, 0, Math.PI * 2);
  ctx.fillStyle = '#0F172A';
  ctx.fill();

  // Small crisp note mark in the corner of the disc.
  ctx.fillStyle = '#E2E8F0';
  ctx.fillRect(cx + 21, cy - 26, 2.5, 16);
  ctx.fillRect(cx + 21, cy - 26, 9, 3);
  ctx.beginPath();
  ctx.ellipse(cx + 19.5, cy - 10, 4, 2.8, -0.35, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

function drawStatusPill(ctx: CanvasRenderingContext2D) {
  ctx.save();
  roundRect(ctx, 4, 4, 64, 16, 4);
  ctx.fillStyle = 'rgba(7, 9, 13, 0.72)';
  ctx.fill();
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.12)';
  ctx.lineWidth = 1;
  ctx.stroke();
  ctx.restore();
}

function drawBottomScrim(ctx: CanvasRenderingContext2D) {
  const scrim = ctx.createLinearGradient(0, 52, 0, SCREEN_SIZE);
  scrim.addColorStop(0, 'rgba(7, 9, 13, 0)');
  scrim.addColorStop(0.54, 'rgba(7, 9, 13, 0.85)');
  scrim.addColorStop(1, 'rgba(7, 9, 13, 0.96)');
  ctx.fillStyle = scrim;
  ctx.fillRect(0, 52, SCREEN_SIZE, SCREEN_SIZE - 52);
}

export function buildMediaScreen(
  session: MediaSessionInfo,
  screenIndex: number,
  showText: boolean,
): GameScreen {
  const title = session.title.trim();
  const artist = session.artist.trim();
  const appName = session.app_name.trim();
  const subtitle = artist || appName;
  const subtitlePlaceholder = artist ? '{media_artist}' : '{media_app}';

  const titleIsLive = showText && title.length > 0 && isDeviceAscii(title);
  const subtitleIsLive = showText && subtitle.length > 0 && isDeviceAscii(subtitle);

  const texts: TextElement[] = [
    live(1, '{media_status}', 8, 6, '#A7F3D0', 4),
  ];
  if (titleIsLive) {
    texts.push(live(2, '{media_title}', 6, 86, '#FFFFFF', 4));
  }
  if (subtitleIsLive) {
    texts.push(live(3, subtitlePlaceholder, 6, 106, '#B8C4D9', 4));
  }

  const paint: ScreenPainter = async (ctx) => {
    const img = session.thumbnail ? await loadDataUrlImage(session.thumbnail) : null;
    if (img) {
      drawCoverInto(ctx, img, 0, 0, SCREEN_SIZE, SCREEN_SIZE);
    } else {
      drawFallbackCover(ctx);
    }

    drawStatusPill(ctx);

    if (showText) {
      drawBottomScrim(ctx);
      ctx.save();
      ctx.textAlign = 'left';
      ctx.textBaseline = 'top';
      ctx.shadowColor = 'rgba(0, 0, 0, 0.85)';
      ctx.shadowBlur = 3;

      if (title.length > 0 && !titleIsLive) {
        ctx.font = `bold 12px ${LABEL_FONT}`;
        ctx.fillStyle = '#FFFFFF';
        ctx.fillText(truncateCanvasText(ctx, title, 116), 6, 86);
      }
      if (subtitle.length > 0 && !subtitleIsLive) {
        ctx.font = `10px ${LABEL_FONT}`;
        ctx.fillStyle = '#B8C4D9';
        ctx.fillText(truncateCanvasText(ctx, subtitle, 116), 6, 105);
      }
      ctx.restore();
    }
  };

  // Status is deliberately excluded so play <-> pause updates via live text
  // without flashing "loading..." from re-sending the image.
  const signature = [
    screenIndex,
    showText ? '1' : '0',
    session.cover_hash ?? 'none',
    title,
    artist,
    appName,
  ].join('|');

  return {
    config: {
      screenIndex,
      textIds: [],
      texts,
    },
    paint,
    signature,
  };
}

export const SAMPLE_MEDIA_SESSION: MediaSessionInfo = {
  supported: true,
  active: true,
  status: 'playing',
  title: 'Get Lucky',
  artist: 'Daft Punk',
  album: 'Random Access Memories',
  app_name: 'Spotify',
  app_id: 'Spotify.exe',
  cover_hash: 'sample',
  thumbnail: null,
  thumbnail_unchanged: false,
};

export function mediaPreviewValues(session: MediaSessionInfo): Record<string, string> {
  return {
    media_title: session.title,
    media_artist: session.artist,
    media_album: session.album,
    media_status: mediaStatusLabel(session.status),
    media_app: session.app_name,
  };
}
