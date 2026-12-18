import { DEVICE_FONTS, LIVE_TEXT_HEIGHT, PC_MONITOR_CLOCK_ID } from '../constants';
import type { DeviceScreen } from '../types/screen';
import { SCREEN_SIZE, deviceFont } from './screenRender';

/**
 * Pictures of what a Times Gate shows now. The device can't return a picture
 * of its screens, so Rust remembers what the app last sent to each one
 * (src-tauri/src/screen_state.rs) and this draws it: the sent picture as is,
 * a live screen's background with its current values (in the same approximate
 * font as the editor preview), or the PC Monitor values. Other dials are
 * drawn by the device itself; only their id is known.
 */

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Failed to decode image'));
    img.src = src;
  });
}

function newCanvas() {
  const canvas = document.createElement('canvas');
  canvas.width = SCREEN_SIZE;
  canvas.height = SCREEN_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas 2D is not available');
  ctx.fillStyle = '#000000';
  ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
  return { canvas, ctx };
}

async function renderLive(screen: DeviceScreen): Promise<string> {
  const { canvas, ctx } = newCanvas();
  if (screen.image) ctx.drawImage(await loadImage(screen.image), 0, 0, SCREEN_SIZE, SCREEN_SIZE);
  for (const text of screen.texts) {
    const font = DEVICE_FONTS.find((f) => f.value === deviceFont(text.font));
    let content = text.text;
    if (font?.chars) content = [...content].filter((c) => font.chars!.includes(c)).join('');
    ctx.save();
    ctx.beginPath();
    ctx.rect(text.x, text.y, text.width, LIVE_TEXT_HEIGHT);
    ctx.clip();
    if (/^\|+$/.test(content)) {
      const width = Math.min(116, Math.round((content.length / 57) * 116));
      ctx.fillStyle = text.color || '#FFFFFF';
      ctx.fillRect(text.x, text.y + 1, width, 12);
      ctx.restore();
      continue;
    }
    ctx.font = `bold ${font?.previewSize ?? 10}px Verdana, sans-serif`;
    ctx.fillStyle = text.color || '#FFFFFF';
    ctx.textBaseline = 'top';
    // The device ignores `align` for these texts: they start at x.
    ctx.textAlign = 'left';
    ctx.fillText(content, text.x, text.y);
    ctx.restore();
  }
  return canvas.toDataURL('image/png');
}

const WEEKDAYS = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT'];

/** Draws the Times Gate PC Monitor dial (`ClockId: 625`) matching the device's own layout. */
export function renderPcMonitorPreview(values: string[] = []): string {
  const { canvas, ctx } = newCanvas();
  const v = (i: number) => values[i] || '--';

  // Header: monitor icon + "PC Monitor"
  ctx.strokeStyle = '#8ad0e0';
  ctx.fillStyle = '#8ad0e0';
  ctx.lineWidth = 2;
  ctx.strokeRect(8, 5, 16, 11);
  ctx.fillRect(14, 16, 4, 2);
  ctx.fillRect(10, 18, 12, 2);

  ctx.textBaseline = 'middle';
  ctx.textAlign = 'left';
  ctx.font = 'bold 15px Verdana, sans-serif';
  ctx.fillStyle = '#9ad8e6';
  ctx.fillText('PC Monitor', 28, 12);

  // Top divider
  ctx.fillStyle = '#3b7384';
  ctx.fillRect(4, 23, 120, 2);

  // Subtle vertical center divider in the grid
  ctx.fillStyle = '#18242c';
  ctx.fillRect(63, 27, 1, 78);

  // --- Top-left: CPU (cyan) ---
  // CPU chip icon
  ctx.strokeStyle = '#29b6f6';
  ctx.fillStyle = '#29b6f6';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(11, 29, 10, 10);
  ctx.fillRect(14, 32, 4, 4);
  for (let p = 0; p < 3; p++) {
    ctx.fillRect(12 + p * 3, 27, 1.5, 2);
    ctx.fillRect(12 + p * 3, 39, 1.5, 2);
    ctx.fillRect(9, 30 + p * 3, 2, 1.5);
    ctx.fillRect(21, 30 + p * 3, 2, 1.5);
  }
  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#29b6f6';
  ctx.textAlign = 'left';
  ctx.fillText('CPU', 26, 34);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#2280ab';
  ctx.fillText('USE', 6, 48);
  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#38e8ff';
  ctx.textAlign = 'right';
  ctx.fillText(v(0), 60, 48);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#2280ab';
  ctx.textAlign = 'center';
  ctx.fillText('TEMP', 33, 62);
  ctx.font = 'bold 13px Verdana, sans-serif';
  ctx.fillStyle = '#38e8ff';
  ctx.fillText(v(2), 33, 75);

  // --- Top-right: GPU (purple/violet) ---
  // GPU card icon
  ctx.strokeStyle = '#9074f0';
  ctx.fillStyle = '#9074f0';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(68, 29, 16, 10);
  ctx.fillRect(71, 32, 4, 4);
  ctx.fillRect(77, 32, 4, 4);

  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#9074f0';
  ctx.textAlign = 'left';
  ctx.fillText('GPU', 88, 34);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#7c5cc8';
  ctx.fillText('USE', 67, 48);
  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#d4a0ff';
  ctx.textAlign = 'right';
  ctx.fillText(v(1), 122, 48);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#7c5cc8';
  ctx.textAlign = 'center';
  ctx.fillText('TEMP', 95, 62);
  ctx.font = 'bold 13px Verdana, sans-serif';
  ctx.fillStyle = '#e090ff';
  ctx.fillText(v(3), 95, 75);

  // --- Bottom-left: RAM (gold/yellow) ---
  // RAM stick icon
  ctx.strokeStyle = '#c8b840';
  ctx.fillStyle = '#c8b840';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(7, 87, 16, 6);
  ctx.fillRect(9, 93, 3, 2);
  ctx.fillRect(14, 93, 3, 2);
  ctx.fillRect(19, 93, 3, 2);

  ctx.font = 'bold 11px Verdana, sans-serif';
  ctx.fillStyle = '#d0c044';
  ctx.textAlign = 'left';
  ctx.fillText('RAM', 27, 90);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#988c34';
  ctx.fillText('USE', 6, 102);
  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#f8e858';
  ctx.textAlign = 'right';
  ctx.fillText(v(4), 60, 102);

  // --- Bottom-right: HDD (blue label + yellow value) ---
  // Drive icon
  ctx.strokeStyle = '#2d8cff';
  ctx.fillStyle = '#2d8cff';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(68, 86, 13, 8);
  ctx.fillRect(71, 89, 2, 2);
  ctx.fillRect(75, 89, 3, 2);

  ctx.font = 'bold 11px Verdana, sans-serif';
  ctx.fillStyle = '#2d8cff';
  ctx.textAlign = 'left';
  ctx.fillText('DISK', 85, 90);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#2570cc';
  ctx.fillText('HDD', 67, 102);
  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#f8e858';
  ctx.textAlign = 'right';
  ctx.fillText(v(5), 122, 102);

  // Bottom divider + clock/date bar
  ctx.fillStyle = '#3b7384';
  ctx.fillRect(4, 109, 120, 2);

  const now = new Date();
  const day = WEEKDAYS[now.getDay()];
  const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
  const date = `${String(now.getDate()).padStart(2, '0')}.${String(now.getMonth() + 1).padStart(2, '0')}`;

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#7ab8c8';
  ctx.textAlign = 'left';
  ctx.fillText(day, 6, 119);

  ctx.font = 'bold 12px Verdana, sans-serif';
  ctx.fillStyle = '#b8ecf8';
  ctx.textAlign = 'center';
  ctx.fillText(time, 64, 119);

  ctx.font = 'bold 10px Verdana, sans-serif';
  ctx.fillStyle = '#7ab8c8';
  ctx.textAlign = 'right';
  ctx.fillText(date, 122, 119);

  return canvas.toDataURL('image/png');
}

/** A picture of the screen, or null for a dial the app can't draw. */
export async function renderDeviceScreen(screen: DeviceScreen): Promise<string | null> {
  switch (screen.kind) {
    case 'image':
      return screen.image;
    case 'live':
      return renderLive(screen);
    case 'dial':
      return screen.clock_id === PC_MONITOR_CLOCK_ID ? renderPcMonitorPreview(screen.values) : null;
  }
}
