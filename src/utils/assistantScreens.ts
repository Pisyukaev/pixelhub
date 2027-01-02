import { encodeAgentGif } from '../api/assistant';
import type {
  AgentState,
  AssistantDeviceProfile,
  AssistantDeviceSettings,
  AssistantSession,
  MascotPackId,
} from '../types/assistant';
import type { AstroTooClockItem, AstroTooItemAssetUpload } from '../types/astrotoo';
import type { TextElement } from '../types/screen';
import {
  drawMascotSprite,
  MASCOT_FRAME_COUNT,
  MASCOT_FRAME_DELAY_MS,
  MASCOT_PALETTES,
  resolveCustomSprite,
  resolveMascotPack,
  STATE_COLORS,
} from './assistantMascots';
import { type GameScreen, LABEL_FONT, live, roundRect } from './gameScreenCanvas';
import {
  loadScreenImageAsset,
  pixooCanvasSize,
  renderScreen,
  SCREEN_SIZE,
  type ScreenPainter,
} from './screenRender';

/**
 * Universal screen builders for AI coding assistant sessions across all Divoom
 * device families:
 * - Times Gate (5 × 128×128 LCDs, live type-23 placeholders, animated GIFs)
 * - AstroToo (1 × 480×480 watchface, optional animated `disp: 13` GIF asset)
 * - Pixoo / Ditoo (1 × 64×64 / 32×32 / 16×16 RGB888 static PNG or animated GIF)
 */

const gifPromiseCache = new Map<string, Promise<string | null>>();
const MASCOT_TG_FRAMES = 3;
const MASCOT_TG_DELAY_MS = 350;

export function getAssistantDeviceProfile(deviceType?: string): AssistantDeviceProfile {
  if (deviceType === 'AstroToo') {
    return {
      family: 'astrotoo',
      screenCount: 1,
      canvasSize: 480,
      supportsLiveText: false,
      supportsAmbientLight: false,
    };
  }
  const pixooSize = pixooCanvasSize(deviceType);
  if (pixooSize !== null) {
    return {
      family: 'pixoo',
      screenCount: 1,
      canvasSize: pixooSize,
      supportsLiveText: false,
      supportsAmbientLight: false,
    };
  }
  return {
    family: 'times-gate',
    screenCount: 5,
    canvasSize: 128,
    supportsLiveText: true,
    supportsAmbientLight: true,
  };
}

function stateLabel(state: AgentState): string {
  switch (state) {
    case 'idle':
      return 'IDLE';
    case 'thinking':
      return 'THINKING';
    case 'working':
      return 'WORKING';
    case 'waiting':
      return 'WAITING!';
    case 'done':
      return 'DONE';
    case 'error':
      return 'ERROR';
  }
}

function agentBadge(agent: string): string {
  switch (agent) {
    case 'claude':
      return 'CLAUDE';
    case 'antigravity':
      return 'ANTIGRAVITY';
    case 'gemini':
      return 'GEMINI';
    case 'cursor':
      return 'CURSOR';
    case 'codex':
      return 'CODEX';
    case 'opencode':
      return 'OPENCODE';
    default:
      return agent.toUpperCase().slice(0, 10) || 'AGENT';
  }
}

export function formatSessionHudLines(
  session: AssistantSession,
  settings: Pick<AssistantDeviceSettings, 'showMetrics' | 'showDetails'>,
): { badge: string; primary: string; secondary: string } {
  const badge = agentBadge(session.agent);
  const label = stateLabel(session.state);
  const primary =
    settings.showDetails && session.state === 'working' && session.tool
      ? session.tool
      : label;

  const metaParts: string[] = [];
  if (session.context_pct != null) metaParts.push(`${Math.round(session.context_pct)}%`);
  if (session.cost_usd != null) {
    metaParts.push(
      session.cost_usd < 10
        ? `$${session.cost_usd.toFixed(2)}`
        : `$${session.cost_usd.toFixed(1)}`,
    );
  } else if (session.limit_pct != null) {
    metaParts.push(`L${Math.round(session.limit_pct)}%`);
  }

  const secondary = settings.showMetrics
    ? metaParts.join(' ') || session.model || session.project || session.tool || ''
    : '';

  return { badge, primary, secondary };
}

function drawCoverImage(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  size: number,
  dx = 0,
  dy = 0,
): void {
  const scale = Math.max(size / img.width, size / img.height);
  const w = img.width * scale;
  const h = img.height * scale;
  ctx.drawImage(img, dx + (size - w) / 2, dy + (size - h) / 2, w, h);
}

function drawAlertBorder(
  ctx: CanvasRenderingContext2D,
  state: AgentState,
  size: number,
  width: number,
  frame = 0,
): void {
  if (state !== 'waiting' && state !== 'error') return;
  const bright = frame % 2 === 0;
  ctx.save();
  ctx.strokeStyle =
    state === 'waiting'
      ? bright
        ? '#F59E0B'
        : '#92400E'
      : bright
        ? '#EF4444'
        : '#7F1D1D';
  ctx.lineWidth = width;
  ctx.strokeRect(width / 2, width / 2, size - width, size - width);
  ctx.restore();
}

async function loadCustomImageElement(source: string | null): Promise<HTMLImageElement | null> {
  if (!source) return null;
  try {
    const asset = await loadScreenImageAsset({ type: 'stored', source });
    return asset.img;
  } catch {
    return null;
  }
}

async function loadCustomGifUrl(source: string | null): Promise<string | null> {
  if (!source) return null;
  try {
    const asset = await loadScreenImageAsset({ type: 'stored', source });
    return asset.gifFrames > 1 ? asset.dataUrl : null;
  } catch {
    return null;
  }
}

async function encodeCanvasGifCached(
  cacheKey: string,
  size: number,
  drawFrame: (ctx: CanvasRenderingContext2D, frame: number) => void,
  frameCount = MASCOT_FRAME_COUNT,
  delayMs = MASCOT_FRAME_DELAY_MS,
): Promise<string | null> {
  const existing = gifPromiseCache.get(cacheKey);
  if (existing) return existing;

  const promise = (async () => {
    try {
      const canvas = document.createElement('canvas');
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext('2d');
      if (!ctx) return null;

      const frames: string[] = [];
      for (let f = 0; f < frameCount; f++) {
        ctx.clearRect(0, 0, size, size);
        drawFrame(ctx, f);
        frames.push(canvas.toDataURL('image/png'));
      }
      return await encodeAgentGif(frames, delayMs, size);
    } catch (error) {
      console.warn('[Assistants] Failed to encode mascot GIF:', error);
      return null;
    }
  })();

  gifPromiseCache.set(cacheKey, promise);
  const result = await promise;
  if (!result) gifPromiseCache.delete(cacheKey);
  return result;
}

// ---------------------------------------------------------------------------
// Times Gate (128×128 with live type-23 placeholders)
// ---------------------------------------------------------------------------

function drawTimesGateChrome(
  ctx: CanvasRenderingContext2D,
  session: AssistantSession,
  packId: MascotPackId,
  overflowBadge?: string | null,
  frame = 0,
  flatForGif = false,
): void {
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  const stateColor = STATE_COLORS[session.state];

  if (flatForGif) {
    // Solid flat bar drastically reduces GIF palette & size for Times Gate memory.
    ctx.fillStyle = '#06080C';
    ctx.fillRect(0, 84, SCREEN_SIZE, SCREEN_SIZE - 84);
  } else {
    const scrim = ctx.createLinearGradient(0, 74, 0, SCREEN_SIZE);
    scrim.addColorStop(0, 'rgba(6, 8, 12, 0)');
    scrim.addColorStop(0.38, 'rgba(6, 8, 12, 0.82)');
    scrim.addColorStop(1, 'rgba(6, 8, 12, 0.96)');
    ctx.fillStyle = scrim;
    ctx.fillRect(0, 74, SCREEN_SIZE, SCREEN_SIZE - 74);
  }

  const badge = agentBadge(session.agent);
  ctx.save();
  ctx.font = `700 9px ${LABEL_FONT}`;
  const maxBadgeW = overflowBadge ? 84 : 112;
  const textW = Math.min(maxBadgeW - 18, ctx.measureText(badge).width);
  const pillW = Math.ceil(textW + 20);
  roundRect(ctx, 4, 4, pillW, 14, 4);
  ctx.fillStyle = 'rgba(7, 9, 13, 0.78)';
  ctx.fill();
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.14)';
  ctx.lineWidth = 1;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(10, 11, 2.5, 0, Math.PI * 2);
  ctx.fillStyle = stateColor;
  ctx.fill();

  ctx.beginPath();
  ctx.rect(15, 4, pillW - 17, 14);
  ctx.clip();
  ctx.fillStyle = pal.accentSoft;
  ctx.textBaseline = 'middle';
  ctx.fillText(badge, 16, 11.5);
  ctx.restore();

  if (overflowBadge) {
    ctx.save();
    ctx.font = `700 9px ${LABEL_FONT}`;
    const ow = Math.ceil(ctx.measureText(overflowBadge).width + 8);
    roundRect(ctx, SCREEN_SIZE - ow - 4, 4, ow, 14, 4);
    ctx.fillStyle = 'rgba(7, 9, 13, 0.82)';
    ctx.fill();
    ctx.fillStyle = '#FCD34D';
    ctx.textBaseline = 'middle';
    ctx.fillText(overflowBadge, SCREEN_SIZE - ow, 11.5);
    ctx.restore();
  }

  drawAlertBorder(ctx, session.state, SCREEN_SIZE, 3, frame);
}

function paintTimesGateFrame(
  ctx: CanvasRenderingContext2D,
  session: AssistantSession,
  packId: MascotPackId,
  frame: number,
  overflowBadge?: string | null,
  customImg?: HTMLImageElement | null,
  flatForGif = false,
): void {
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  if (flatForGif) {
    ctx.fillStyle = pal.bgBottom;
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
  } else {
    const grad = ctx.createLinearGradient(0, 0, 0, SCREEN_SIZE);
    grad.addColorStop(0, pal.bgTop);
    grad.addColorStop(1, pal.bgBottom);
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
  }

  if (customImg) {
    drawCoverImage(ctx, customImg, SCREEN_SIZE);
  } else {
    drawMascotSprite(ctx, packId, session.state, frame, 24, 14, 80, {
      drawBackdrop: false,
      drawBorder: false,
    });
  }

  drawTimesGateChrome(ctx, session, packId, overflowBadge, frame, flatForGif);
}

export function assistantPreviewValues(
  session: AssistantSession,
  slotIndex: number,
): Record<string, string> {
  const prefix = `agent_s${slotIndex}_`;
  const ctxStr = session.context_pct != null ? `${Math.round(session.context_pct)}%` : '--';
  const costStr =
    session.cost_usd != null
      ? session.cost_usd < 10
        ? `$${session.cost_usd.toFixed(2)}`
        : `$${session.cost_usd.toFixed(1)}`
      : '--';
  const limitStr = session.limit_pct != null ? `L${Math.round(session.limit_pct)}%` : '--';

  const metaParts: string[] = [];
  if (session.context_pct != null) metaParts.push(ctxStr);
  if (session.cost_usd != null) metaParts.push(costStr);
  else if (session.limit_pct != null) metaParts.push(limitStr);
  const meta =
    metaParts.join(' ') ||
    session.model ||
    session.project ||
    session.tool ||
    '--';

  const label = stateLabel(session.state);
  const tool = session.tool || label;

  return {
    [`${prefix}status`]: label,
    [`${prefix}name`]: agentBadge(session.agent),
    [`${prefix}tool`]: tool,
    [`${prefix}project`]: session.project || '--',
    [`${prefix}model`]: session.model || '--',
    [`${prefix}ctx`]: ctxStr,
    [`${prefix}cost`]: costStr,
    [`${prefix}limit`]: limitStr,
    [`${prefix}meta`]: meta,
  };
}

export interface AssistantBuiltScreen extends GameScreen {
  animatedBackground?: () => Promise<string | null>;
}

export function buildAssistantScreen(
  slotIndex: number,
  session: AssistantSession,
  settings: Pick<AssistantDeviceSettings, 'animated' | 'showMetrics' | 'showDetails'>,
  overflowBadge?: string | null,
): AssistantBuiltScreen {
  const packId = resolveMascotPack(session.agent);
  const customSprite = resolveCustomSprite(session.agent, session.state);
  const stateColor = STATE_COLORS[session.state];

  const primaryTemplate =
    settings.showDetails && session.state === 'working' && session.tool
      ? `{agent_s${slotIndex}_tool}`
      : `{agent_s${slotIndex}_status}`;

  const texts: TextElement[] = [
    live(1, primaryTemplate, 6, 88, stateColor, 4),
  ];
  if (settings.showMetrics) {
    texts.push(live(2, `{agent_s${slotIndex}_meta}`, 6, 108, '#CBD5E1', 4));
  }

  const paint: ScreenPainter = async (ctx) => {
    const customImg = await loadCustomImageElement(customSprite);
    paintTimesGateFrame(ctx, session, packId, 0, overflowBadge, customImg);
  };

  let animatedBackground: (() => Promise<string | null>) | undefined;
  if (settings.animated) {
    if (customSprite) {
      animatedBackground = () => loadCustomGifUrl(customSprite);
    } else {
      const key = `tg-flat|${packId}|${session.agent}|${session.state}|${overflowBadge ?? ''}`;
      animatedBackground = () =>
        encodeCanvasGifCached(
          key,
          SCREEN_SIZE,
          (ctx, f) => paintTimesGateFrame(ctx, session, packId, f, overflowBadge, null, true),
          MASCOT_TG_FRAMES,
          MASCOT_TG_DELAY_MS,
        );
    }
  }

  const signature = [
    'tg',
    session.session_id,
    session.agent,
    session.state,
    packId,
    customSprite ?? '',
    settings.animated ? 'anim' : 'static',
    settings.showMetrics ? 'm' : '',
    settings.showDetails ? 'd' : '',
    primaryTemplate,
    overflowBadge ?? '',
  ].join('|');

  return {
    config: { screenIndex: slotIndex, texts, textIds: [1, 2, 3, 4] },
    paint,
    animatedBackground,
    signature,
  };
}

// ---------------------------------------------------------------------------
// Pixoo / Ditoo (64×64, 32×32, 16×16 baked RGB888)
// ---------------------------------------------------------------------------

function paintPixooFrame(
  ctx: CanvasRenderingContext2D,
  size: number,
  session: AssistantSession,
  packId: MascotPackId,
  settings: Pick<AssistantDeviceSettings, 'showMetrics' | 'showDetails'>,
  frame: number,
  overflowBadge?: string | null,
  customImg?: HTMLImageElement | null,
): void {
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  const stateColor = STATE_COLORS[session.state];
  const hud = formatSessionHudLines(session, settings);

  ctx.imageSmoothingEnabled = false;
  ctx.fillStyle = pal.bgBottom;
  ctx.fillRect(0, 0, size, size);

  if (size <= 16) {
    if (customImg) {
      drawCoverImage(ctx, customImg, size);
    } else {
      drawMascotSprite(ctx, packId, session.state, frame, 0, 0, size, {
        drawBackdrop: true,
        drawBorder: true,
      });
    }
    return;
  }

  if (size <= 32) {
    if (customImg) {
      drawCoverImage(ctx, customImg, size);
    } else {
      drawMascotSprite(ctx, packId, session.state, frame, 4, 2, 24, {
        drawBackdrop: false,
        drawBorder: false,
      });
    }
    // Crisp top state dot & bottom status bar.
    ctx.fillStyle = stateColor;
    ctx.fillRect(2, 2, 4, 4);
    ctx.fillStyle = 'rgba(0, 0, 0, 0.72)';
    ctx.fillRect(0, size - 6, size, 6);
    ctx.fillStyle = stateColor;
    const barW =
      session.state === 'waiting' || session.state === 'error'
        ? size - 2
        : Math.max(8, Math.round((size - 2) * (frame % 2 === 0 ? 0.85 : 0.65)));
    ctx.fillRect(1, size - 4, barW, 2);
    drawAlertBorder(ctx, session.state, size, 1, frame);
    return;
  }

  // 64×64 layout: top dot + compact badge, crisp 38×38 mascot, bottom status + meta.
  const grad = ctx.createLinearGradient(0, 0, 0, size);
  grad.addColorStop(0, pal.bgTop);
  grad.addColorStop(1, pal.bgBottom);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, size, size);

  if (customImg) {
    drawCoverImage(ctx, customImg, size);
  } else {
    drawMascotSprite(ctx, packId, session.state, frame, 13, 9, 38, {
      drawBackdrop: false,
      drawBorder: false,
    });
  }

  // Bottom scrim.
  ctx.fillStyle = 'rgba(6, 8, 12, 0.82)';
  ctx.fillRect(0, 44, size, 20);

  // Top bar.
  ctx.fillStyle = stateColor;
  ctx.fillRect(3, 3, 4, 4);
  ctx.font = 'bold 6px Consolas, monospace';
  ctx.textBaseline = 'top';
  ctx.fillStyle = pal.accentSoft;
  ctx.fillText(hud.badge.slice(0, overflowBadge ? 6 : 9), 9, 2);
  if (overflowBadge) {
    ctx.fillStyle = '#FCD34D';
    ctx.textAlign = 'right';
    ctx.fillText(overflowBadge, size - 2, 2);
    ctx.textAlign = 'left';
  }

  // Bottom lines.
  ctx.font = 'bold 7px Consolas, monospace';
  ctx.fillStyle = stateColor;
  ctx.textAlign = 'center';
  ctx.fillText(hud.primary.slice(0, 10), size / 2, 46);
  if (hud.secondary) {
    ctx.font = '6px Consolas, monospace';
    ctx.fillStyle = '#CBD5E1';
    ctx.fillText(hud.secondary.slice(0, 12), size / 2, 55);
  }
  ctx.textAlign = 'left';
  drawAlertBorder(ctx, session.state, size, 2, frame);
}

export interface PixooAssistantPayload {
  renderPng: () => Promise<string>;
  renderGif?: () => Promise<string | null>;
  signature: string;
}

export function buildPixooAssistantScreen(
  canvasSize: number,
  session: AssistantSession,
  settings: Pick<AssistantDeviceSettings, 'animated' | 'showMetrics' | 'showDetails'>,
  overflowBadge?: string | null,
): PixooAssistantPayload {
  const packId = resolveMascotPack(session.agent);
  const customSprite = resolveCustomSprite(session.agent, session.state);
  const hud = formatSessionHudLines(session, settings);

  const renderPng = async () => {
    const customImg = await loadCustomImageElement(customSprite);
    const canvas = document.createElement('canvas');
    canvas.width = canvasSize;
    canvas.height = canvasSize;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Canvas 2D is not available');
    paintPixooFrame(ctx, canvasSize, session, packId, settings, 0, overflowBadge, customImg);
    return canvas.toDataURL('image/png');
  };

  let renderGif: (() => Promise<string | null>) | undefined;
  if (settings.animated) {
    if (customSprite) {
      renderGif = () => loadCustomGifUrl(customSprite);
    } else {
      const key = `px${canvasSize}|${packId}|${session.agent}|${session.state}|${hud.primary}|${hud.secondary}|${overflowBadge ?? ''}`;
      renderGif = () =>
        encodeCanvasGifCached(key, canvasSize, (ctx, f) =>
          paintPixooFrame(ctx, canvasSize, session, packId, settings, f, overflowBadge, null),
        );
    }
  }

  const signature = [
    `px${canvasSize}`,
    session.session_id,
    session.agent,
    session.state,
    packId,
    customSprite ?? '',
    settings.animated ? 'anim' : 'static',
    hud.primary,
    hud.secondary,
    overflowBadge ?? '',
  ].join('|');

  return { renderPng, renderGif, signature };
}

// ---------------------------------------------------------------------------
// AstroToo (480×480 watchface with optional animated disp:13 GIF element)
// ---------------------------------------------------------------------------

const ASTROTOO_SIZE = 480;
const ASTROTOO_MASCOT_SIZE = 256;
const ASTROTOO_MASCOT_X = (ASTROTOO_SIZE - ASTROTOO_MASCOT_SIZE) / 2;
const ASTROTOO_MASCOT_Y = 76;

function paintAstroTooBackground(
  ctx: CanvasRenderingContext2D,
  session: AssistantSession,
  packId: MascotPackId,
  settings: Pick<AssistantDeviceSettings, 'showMetrics' | 'showDetails'>,
  overflowBadge?: string | null,
  staticMascot?: HTMLImageElement | null,
  drawInlineMascot = false,
): void {
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  const stateColor = STATE_COLORS[session.state];
  const hud = formatSessionHudLines(session, settings);

  const grad = ctx.createLinearGradient(0, 0, 0, ASTROTOO_SIZE);
  grad.addColorStop(0, pal.bgTop);
  grad.addColorStop(1, pal.bgBottom);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, ASTROTOO_SIZE, ASTROTOO_SIZE);

  // Subtle ambient glow behind the mascot area.
  const glow = ctx.createRadialGradient(
    ASTROTOO_SIZE / 2,
    ASTROTOO_MASCOT_Y + ASTROTOO_MASCOT_SIZE / 2,
    24,
    ASTROTOO_SIZE / 2,
    ASTROTOO_MASCOT_Y + ASTROTOO_MASCOT_SIZE / 2,
    180,
  );
  glow.addColorStop(0, `${pal.accent}33`);
  glow.addColorStop(1, 'rgba(0,0,0,0)');
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, ASTROTOO_SIZE, ASTROTOO_SIZE);

  if (staticMascot) {
    drawCoverImage(
      ctx,
      staticMascot,
      ASTROTOO_MASCOT_SIZE,
      ASTROTOO_MASCOT_X,
      ASTROTOO_MASCOT_Y,
    );
  } else if (drawInlineMascot) {
    drawMascotSprite(
      ctx,
      packId,
      session.state,
      0,
      ASTROTOO_MASCOT_X,
      ASTROTOO_MASCOT_Y,
      ASTROTOO_MASCOT_SIZE,
      { drawBackdrop: false, drawBorder: false },
    );
  }

  // Top agent pill.
  ctx.save();
  ctx.font = `700 22px ${LABEL_FONT}`;
  const badgeW = Math.ceil(ctx.measureText(hud.badge).width);
  const pillW = Math.min(340, badgeW + 58);
  roundRect(ctx, 20, 20, pillW, 44, 14);
  ctx.fillStyle = 'rgba(7, 9, 13, 0.78)';
  ctx.fill();
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.14)';
  ctx.lineWidth = 2;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(44, 42, 8, 0, Math.PI * 2);
  ctx.fillStyle = stateColor;
  ctx.fill();

  ctx.fillStyle = pal.accentSoft;
  ctx.textBaseline = 'middle';
  ctx.fillText(hud.badge, 64, 43);
  ctx.restore();

  if (overflowBadge) {
    ctx.save();
    ctx.font = `700 22px ${LABEL_FONT}`;
    const ow = Math.ceil(ctx.measureText(overflowBadge).width + 28);
    roundRect(ctx, ASTROTOO_SIZE - ow - 20, 20, ow, 44, 14);
    ctx.fillStyle = 'rgba(7, 9, 13, 0.82)';
    ctx.fill();
    ctx.fillStyle = '#FCD34D';
    ctx.textBaseline = 'middle';
    ctx.fillText(overflowBadge, ASTROTOO_SIZE - ow - 6, 43);
    ctx.restore();
  }

  // Bottom HUD scrim & text.
  const scrim = ctx.createLinearGradient(0, 310, 0, ASTROTOO_SIZE);
  scrim.addColorStop(0, 'rgba(6, 8, 12, 0)');
  scrim.addColorStop(0.35, 'rgba(6, 8, 12, 0.84)');
  scrim.addColorStop(1, 'rgba(6, 8, 12, 0.96)');
  ctx.fillStyle = scrim;
  ctx.fillRect(0, 310, ASTROTOO_SIZE, ASTROTOO_SIZE - 310);

  ctx.save();
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.font = `800 38px ${LABEL_FONT}`;
  ctx.fillStyle = stateColor;
  ctx.fillText(hud.primary, ASTROTOO_SIZE / 2, hud.secondary ? 388 : 408);

  if (hud.secondary) {
    ctx.font = `600 26px ${LABEL_FONT}`;
    ctx.fillStyle = '#CBD5E1';
    ctx.fillText(hud.secondary, ASTROTOO_SIZE / 2, 434);
  }
  ctx.restore();

  drawAlertBorder(ctx, session.state, ASTROTOO_SIZE, 10, 0);
}

export interface AstroTooAssistantPayload {
  render: () => Promise<{
    backgroundData: string;
    backgroundColor: string;
    items: Omit<AstroTooClockItem, 'localAsset'>[];
    itemAssets: AstroTooItemAssetUpload[];
  }>;
  signature: string;
}

export function buildAstroTooAssistantScreen(
  session: AssistantSession,
  settings: Pick<AssistantDeviceSettings, 'animated' | 'showMetrics' | 'showDetails'>,
  overflowBadge?: string | null,
): AstroTooAssistantPayload {
  const packId = resolveMascotPack(session.agent);
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  const customSprite = resolveCustomSprite(session.agent, session.state);
  const hud = formatSessionHudLines(session, settings);

  const render = async () => {
    let gifUrl: string | null = null;
    if (settings.animated) {
      if (customSprite) {
        gifUrl = await loadCustomGifUrl(customSprite);
      } else {
        const key = `at|${packId}|${session.state}`;
        gifUrl = await encodeCanvasGifCached(key, ASTROTOO_MASCOT_SIZE, (ctx, f) =>
          drawMascotSprite(ctx, packId, session.state, f, 0, 0, ASTROTOO_MASCOT_SIZE, {
            drawBackdrop: true,
            drawBorder: false,
          }),
        );
      }
    }

    const staticImg = !gifUrl && customSprite ? await loadCustomImageElement(customSprite) : null;

    const canvas = document.createElement('canvas');
    canvas.width = ASTROTOO_SIZE;
    canvas.height = ASTROTOO_SIZE;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Canvas 2D is not available');

    paintAstroTooBackground(
      ctx,
      session,
      packId,
      settings,
      overflowBadge,
      staticImg,
      !gifUrl && !staticImg,
    );
    const backgroundData = canvas.toDataURL('image/png');

    if (gifUrl) {
      const item: Omit<AstroTooClockItem, 'localAsset'> = {
        item_id: 'DispItem_1',
        disp: 13,
        font: 0,
        size: 0,
        x: ASTROTOO_MASCOT_X,
        y: ASTROTOO_MASCOT_Y,
        w: ASTROTOO_MASCOT_SIZE,
        h: ASTROTOO_MASCOT_SIZE,
        alig: 3,
        sep: 0,
        angle: 0,
        hier: 1,
        transp: 100,
        animation: 0,
        image_id: 0,
        image_addr: '',
        color_1: '#ffffff',
        color_2: '#000000',
        info: '',
      };
      return {
        backgroundData,
        backgroundColor: pal.bgBottom,
        items: [item],
        itemAssets: [{ item_index: 0, data: gifUrl }],
      };
    }

    return {
      backgroundData,
      backgroundColor: pal.bgBottom,
      items: [],
      itemAssets: [],
    };
  };

  const signature = [
    'at',
    session.session_id,
    session.agent,
    session.state,
    packId,
    customSprite ?? '',
    settings.animated ? 'anim' : 'static',
    hud.primary,
    hud.secondary,
    overflowBadge ?? '',
  ].join('|');

  return { render, signature };
}

// ---------------------------------------------------------------------------
// Universal preview renderer for AssistantsView
// ---------------------------------------------------------------------------

export async function renderUniversalPreview(
  profile: AssistantDeviceProfile,
  slotIndex: number,
  session: AssistantSession,
  settings: Pick<AssistantDeviceSettings, 'animated' | 'showMetrics' | 'showDetails'>,
  overflowBadge?: string | null,
): Promise<string> {
  if (profile.family === 'pixoo') {
    return buildPixooAssistantScreen(profile.canvasSize, session, settings, overflowBadge).renderPng();
  }
  if (profile.family === 'astrotoo') {
    const packId = resolveMascotPack(session.agent);
    const customSprite = resolveCustomSprite(session.agent, session.state);
    const customImg = await loadCustomImageElement(customSprite);
    const canvas = document.createElement('canvas');
    canvas.width = ASTROTOO_SIZE;
    canvas.height = ASTROTOO_SIZE;
    const ctx = canvas.getContext('2d');
    if (!ctx) return '';
    paintAstroTooBackground(
      ctx,
      session,
      packId,
      settings,
      overflowBadge,
      customImg,
      !customImg,
    );
    return canvas.toDataURL('image/png');
  }
  const screen = buildAssistantScreen(slotIndex, session, settings, overflowBadge);
  const rendered = await renderScreen(screen.config, {
    paint: screen.paint,
    values: assistantPreviewValues(session, slotIndex),
  });
  return rendered.dataUrl;
}

export const SAMPLE_ASSISTANT_SESSION: AssistantSession = {
  session_id: 'preview-claude',
  agent: 'claude',
  state: 'working',
  tool: 'Edit',
  project: 'pixelhub',
  model: 'Opus',
  context_pct: 42,
  cost_usd: 0.45,
  limit_pct: 18,
  label: null,
  updated_at_ms: Date.now(),
  age_secs: 2,
};

export const SAMPLE_ASSISTANT_SESSIONS: AssistantSession[] = [
  SAMPLE_ASSISTANT_SESSION,
  {
    session_id: 'preview-antigravity',
    agent: 'antigravity',
    state: 'waiting',
    tool: 'Question',
    project: 'pixelhub',
    model: 'Gemini',
    context_pct: null,
    cost_usd: null,
    limit_pct: null,
    label: null,
    updated_at_ms: Date.now(),
    age_secs: 1,
  },
  {
    session_id: 'preview-codex',
    agent: 'codex',
    state: 'thinking',
    tool: null,
    project: 'api',
    model: 'o3',
    context_pct: 28,
    cost_usd: null,
    limit_pct: null,
    label: null,
    updated_at_ms: Date.now(),
    age_secs: 3,
  },
  {
    session_id: 'preview-gemini',
    agent: 'gemini',
    state: 'done',
    tool: null,
    project: 'docs',
    model: 'Flash',
    context_pct: 15,
    cost_usd: null,
    limit_pct: null,
    label: null,
    updated_at_ms: Date.now(),
    age_secs: 5,
  },
  {
    session_id: 'preview-cursor',
    agent: 'cursor',
    state: 'working',
    tool: 'Shell',
    project: 'web',
    model: 'Sonnet',
    context_pct: 61,
    cost_usd: null,
    limit_pct: null,
    label: null,
    updated_at_ms: Date.now(),
    age_secs: 2,
  },
];
