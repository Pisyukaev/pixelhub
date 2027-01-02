import {
  AGENT_DEFAULT_PACK,
  type AgentState,
  type AssistantMascotConfig,
  type MascotPackId,
} from '../types/assistant';

/**
 * Five original 16×16 procedural pixel-art mascot packs (no third-party logos
 * or characters), each rendered with 4 crisp animation frames for every state:
 * `idle`, `thinking`, `working`, `waiting`, `done`, `error`.
 *
 * Users can pick any pack per agent and override any state with a custom
 * PNG or animated GIF stored via `image_store.rs`.
 */

export const MASCOT_STORAGE_KEY = 'assistant_mascots';
export const MASCOT_FRAME_COUNT = 4;
export const MASCOT_FRAME_DELAY_MS = 220;

export interface MascotPalette {
  name: string;
  accent: string;
  accentSoft: string;
  body: string;
  bodyLight: string;
  bodyDark: string;
  eye: string;
  bgTop: string;
  bgBottom: string;
  cheek: string;
}

export const MASCOT_PALETTES: Record<MascotPackId, MascotPalette> = {
  spark: {
    name: 'Spark',
    accent: '#F59E0B',
    accentSoft: '#FCD34D',
    body: '#D97757',
    bodyLight: '#F4A282',
    bodyDark: '#8C3F2B',
    eye: '#18121E',
    bgTop: '#241612',
    bgBottom: '#110B0A',
    cheek: '#FF9E9E',
  },
  orbit: {
    name: 'Orbit',
    accent: '#22D3EE',
    accentSoft: '#A5F3FC',
    body: '#4F46E5',
    bodyLight: '#818CF8',
    bodyDark: '#312E81',
    eye: '#ECFEFF',
    bgTop: '#121330',
    bgBottom: '#070816',
    cheek: '#38BDF8',
  },
  crystal: {
    name: 'Crystal',
    accent: '#38BDF8',
    accentSoft: '#BAE6FD',
    body: '#2563EB',
    bodyLight: '#60A5FA',
    bodyDark: '#1E3A8A',
    eye: '#E0F2FE',
    bgTop: '#0E1B30',
    bgBottom: '#080E18',
    cheek: '#A78BFA',
  },
  bot: {
    name: 'Bot',
    accent: '#34D399',
    accentSoft: '#A7F3D0',
    body: '#0F766E',
    bodyLight: '#2DD4BF',
    bodyDark: '#134E4A',
    eye: '#A7F3D0',
    bgTop: '#0D211E',
    bgBottom: '#07110F',
    cheek: '#6EE7B7',
  },
  ghost: {
    name: 'Ghost',
    accent: '#A78BFA',
    accentSoft: '#DDD6FE',
    body: '#6D28D9',
    bodyLight: '#A78BFA',
    bodyDark: '#4C1D95',
    eye: '#F5F3FF',
    bgTop: '#1A122C',
    bgBottom: '#0C0816',
    cheek: '#F472B6',
  },
  cat: {
    name: 'Cat',
    accent: '#FB923C',
    accentSoft: '#FED7AA',
    body: '#334155',
    bodyLight: '#64748B',
    bodyDark: '#1E293B',
    eye: '#FDBA74',
    bgTop: '#1E1A18',
    bgBottom: '#0D0B0A',
    cheek: '#FDA4AF',
  },
};

export const STATE_COLORS: Record<AgentState, string> = {
  idle: '#94A3B8',
  thinking: '#38BDF8',
  working: '#34D399',
  waiting: '#F59E0B',
  done: '#4ADE80',
  error: '#F87171',
};

/** 16×16 character pixel sprites. `.` empty, `B` body, `L` light, `D` dark, `A` accent, `S` soft accent, `C` cheek */
const PACK_SPRITES: Record<MascotPackId, string[]> = {
  // Original ember crab / spark critter
  spark: [
    '................',
    '................',
    '.....L....L.....',
    '....BLLLLLLB....',
    '..B.BBBBBBBB.B..',
    '.BB.BBLBBLLB.BB.',
    '.B..BBBBBBBB..B.',
    '..BBBBBBBBBBBB..',
    '...BBCBBBBCCB...',
    '...BBBBBBBBBB...',
    '...BDBBBBBDBD...',
    '....B.B..B.B....',
    '....D.D..D.D....',
    '................',
    '................',
    '................',
  ],
  // Original hovering orbital planet / visor orb
  orbit: [
    '................',
    '................',
    '......LLLL......',
    '....LLBBBBLL....',
    '...LBBBBBBBBL...',
    '..SBBBBBBBBBBS..',
    '.S.BBBBBBBBBB.S.',
    '.A.BBCCBBCCBB.A.',
    '..ABBBBBBBBBBA..',
    '...ABBBBBBBBA...',
    '...DBBBBBBBBD...',
    '....DDLLLLDD....',
    '......DDDD......',
    '................',
    '................',
    '................',
  ],
  // Original hovering geometric gem
  crystal: [
    '................',
    '.......SS.......',
    '......SLLS......',
    '.....SLLLLS.....',
    '....BLLLLLLB....',
    '...BBLLBBLLBB...',
    '...BBBBBBBBBB...',
    '...BBBBBBBBBB...',
    '...DBBCCCCBBD...',
    '....DBBBBBBD....',
    '.....DBBBBD.....',
    '......DDDD......',
    '.......DD.......',
    '................',
    '................',
    '................',
  ],
  // Original retro CRT terminal robot
  bot: [
    '................',
    '.......AA.......',
    '.......DD.......',
    '...LLLLLLLLLL...',
    '..LBBBBBBBBBBL..',
    '..LBDLLLLLLDBL..',
    '..LBDDDDDDDDLB..',
    '..LBDDDDDDDDLB..',
    '..LBDDDDDDDDLB..',
    '..LBBBBBBBBBBL..',
    '...DDDDDDDDDD...',
    '....BB.AA.BB....',
    '...BBB.AA.BBB...',
    '................',
    '................',
    '................',
  ],
  // Original hooded visor sprite
  ghost: [
    '................',
    '......LLLL......',
    '....LLBBBBLL....',
    '...LBBBBBBBBL...',
    '...BBDDDDDDBB...',
    '..LBBDDDDDDBBL..',
    '..LBBDDDDDDBBL..',
    '..LBBBBBBBBBBL..',
    '..LBBCCBBCCBBL..',
    '..LBBBBBBBBBBL..',
    '..BBBBBBBBBBBB..',
    '..BBB.BBBB.BBB..',
    '..BB..BBBB..BB..',
    '................',
    '................',
    '................',
  ],
  // Original cyber cat
  cat: [
    '................',
    '..A..L....L..A..',
    '..LL.L....L.LL..',
    '..LBBBBBBBBBBL..',
    '..LBBBBBBBBBBL..',
    '..BBBBBBBBBBBB..',
    '..BBBBBBBBBBBB..',
    '..BBCCBBBBCCBB..',
    '..BBBBBSBBBBBB..',
    '...BBBBBBBBBB...',
    '...DBBBBBBBBD...',
    '....DD....DD....',
    '................',
    '................',
    '................',
    '................',
  ],
};

/** Eye positions (left eye x, right eye x, y) inside the 16×16 grid for each pack. */
const PACK_EYES: Record<MascotPackId, { lx: number; rx: number; y: number }> = {
  spark: { lx: 5, rx: 10, y: 6 },
  orbit: { lx: 5, rx: 10, y: 5 },
  crystal: { lx: 5, rx: 10, y: 6 },
  bot: { lx: 5, rx: 10, y: 6 },
  ghost: { lx: 5, rx: 10, y: 5 },
  cat: { lx: 5, rx: 10, y: 5 },
};

function drawPx(
  ctx: CanvasRenderingContext2D,
  gx: number,
  gy: number,
  color: string,
  ox: number,
  oy: number,
  pxSize: number,
) {
  if (gx < 0 || gy < 0 || gx >= 16 || gy >= 16) return;
  ctx.fillStyle = color;
  ctx.fillRect(ox + gx * pxSize, oy + gy * pxSize, pxSize, pxSize);
}

/**
 * Draws one frame of a built-in animated mascot onto `ctx` at the given rect.
 * Designed for crisp nearest-neighbor pixel art at any size (48×48 UI preview
 * or 128×128 Times Gate screen).
 */
export function drawMascotSprite(
  ctx: CanvasRenderingContext2D,
  packId: MascotPackId,
  state: AgentState,
  frame: number,
  x: number,
  y: number,
  size: number,
  options?: { drawBackdrop?: boolean; drawBorder?: boolean },
): void {
  const f = ((frame % MASCOT_FRAME_COUNT) + MASCOT_FRAME_COUNT) % MASCOT_FRAME_COUNT;
  const pal = MASCOT_PALETTES[packId] ?? MASCOT_PALETTES.spark;
  const sprite = PACK_SPRITES[packId] ?? PACK_SPRITES.spark;
  const eyes = PACK_EYES[packId] ?? PACK_EYES.spark;
  const px = size / 16;

  ctx.save();
  ctx.imageSmoothingEnabled = false;

  if (options?.drawBackdrop) {
    const grad = ctx.createLinearGradient(x, y, x, y + size);
    grad.addColorStop(0, pal.bgTop);
    grad.addColorStop(1, pal.bgBottom);
    ctx.fillStyle = grad;
    ctx.fillRect(x, y, size, size);
  }

  // Animated border pulse for urgent states (waiting / error).
  if (options?.drawBorder) {
    if (state === 'waiting') {
      const bright = f % 2 === 0;
      ctx.strokeStyle = bright ? '#F59E0B' : '#92400E';
      ctx.lineWidth = Math.max(2, Math.round(size / 32));
      ctx.strokeRect(x + 1, y + 1, size - 2, size - 2);
    } else if (state === 'error') {
      const bright = f % 2 === 0;
      ctx.strokeStyle = bright ? '#EF4444' : '#7F1D1D';
      ctx.lineWidth = Math.max(2, Math.round(size / 32));
      ctx.strokeRect(x + 1, y + 1, size - 2, size - 2);
    }
  }

  // Compute subtle per-state bounce / sway offsets (in grid pixels).
  let dx = 0;
  let dy = 0;
  if (state === 'idle') {
    dy = f === 1 || f === 2 ? 0.5 : 0;
  } else if (state === 'thinking') {
    dx = f === 1 ? -0.5 : f === 3 ? 0.5 : 0;
    dy = f % 2 === 0 ? 0 : -0.35;
  } else if (state === 'working') {
    dy = f % 2 === 0 ? -0.6 : 0.4;
  } else if (state === 'waiting') {
    dy = f === 0 || f === 2 ? -0.8 : 0.2;
  } else if (state === 'done') {
    dy = f === 1 ? -1.0 : f === 2 ? -0.4 : 0;
  } else if (state === 'error') {
    dx = f === 0 ? -0.6 : f === 2 ? 0.6 : 0;
  }

  const ox = Math.round(x + dx * px);
  const oy = Math.round(y + dy * px);

  // Soft ground shadow.
  const shadowW = state === 'done' && f === 1 ? 6 : 8;
  ctx.fillStyle = 'rgba(0,0,0,0.38)';
  ctx.fillRect(
    Math.round(x + (8 - shadowW / 2) * px),
    Math.round(y + 13.5 * px),
    Math.round(shadowW * px),
    Math.round(1.1 * px),
  );

  // Orbiting crystal sparks / extra pack flair.
  if (packId === 'orbit') {
    const orbit = [
      [1, 6],
      [4, 2],
      [14, 5],
      [11, 12],
    ];
    const [sx, sy] = orbit[f];
    drawPx(ctx, sx, sy, pal.accentSoft, Math.round(x), Math.round(y), px);
    const [s2x, s2y] = orbit[(f + 2) % 4];
    drawPx(ctx, s2x, s2y, pal.accent, Math.round(x), Math.round(y), px);
  } else if (packId === 'crystal') {
    const orbit = [
      [2, 5],
      [13, 3],
      [13, 9],
      [2, 9],
    ];
    const [sx, sy] = orbit[f];
    drawPx(ctx, sx, sy, pal.accentSoft, Math.round(x), Math.round(y), px);
  } else if (packId === 'bot' && f % 2 === 0) {
    drawPx(ctx, 7, 1, pal.accentSoft, ox, oy, px);
  } else if (packId === 'spark' && f % 2 === 1) {
    drawPx(ctx, 2, 3, pal.accentSoft, Math.round(x), Math.round(y), px);
    drawPx(ctx, 13, 2, pal.accent, Math.round(x), Math.round(y), px);
  }

  // Body sprite.
  for (let row = 0; row < 16; row++) {
    const line = sprite[row];
    for (let col = 0; col < 16; col++) {
      const ch = line[col];
      if (ch === '.') continue;
      let color = pal.body;
      if (ch === 'L') color = pal.bodyLight;
      else if (ch === 'D') color = pal.bodyDark;
      else if (ch === 'A') color = pal.accent;
      else if (ch === 'S') color = pal.accentSoft;
      else if (ch === 'C') color = pal.cheek;
      drawPx(ctx, col, row, color, ox, oy, px);
    }
  }

  // Expressive eyes per state.
  if (state === 'idle' && f === 3) {
    // Blinking closed line.
    drawPx(ctx, eyes.lx, eyes.y + 1, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y + 1, pal.eye, ox, oy, px);
  } else if (state === 'done') {
    // Happy upward eyes `^ ^`.
    drawPx(ctx, eyes.lx, eyes.y, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.lx + 1, eyes.y + 1, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y + 1, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.rx + 1, eyes.y, pal.eye, ox, oy, px);
  } else if (state === 'error') {
    // `x x` eyes in red.
    drawPx(ctx, eyes.lx, eyes.y, '#FCA5A5', ox, oy, px);
    drawPx(ctx, eyes.lx + 1, eyes.y + 1, '#FCA5A5', ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y + 1, '#FCA5A5', ox, oy, px);
    drawPx(ctx, eyes.rx + 1, eyes.y, '#FCA5A5', ox, oy, px);
  } else if (state === 'waiting') {
    // Wide alert eyes.
    drawPx(ctx, eyes.lx, eyes.y, '#FEF08A', ox, oy, px);
    drawPx(ctx, eyes.lx, eyes.y + 1, '#F59E0B', ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y, '#FEF08A', ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y + 1, '#F59E0B', ox, oy, px);
  } else if (state === 'thinking') {
    const look = f === 1 ? -0.4 : f === 3 ? 0.4 : 0;
    const eyeOx = Math.round(ox + look * px);
    drawPx(ctx, eyes.lx, eyes.y, pal.eye, eyeOx, oy, px);
    drawPx(ctx, eyes.rx, eyes.y, pal.eye, eyeOx, oy, px);
  } else {
    // Normal bright attentive eyes.
    drawPx(ctx, eyes.lx, eyes.y, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.lx, eyes.y + 1, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y, pal.eye, ox, oy, px);
    drawPx(ctx, eyes.rx, eyes.y + 1, pal.eye, ox, oy, px);
  }

  // State indicator badges in the top-right corner of the character box.
  const bx = Math.round(x);
  const by = Math.round(y);
  if (state === 'thinking') {
    for (let i = 0; i < 3; i++) {
      const active = i <= (f % 3);
      drawPx(ctx, 11 + i * 2, 1 + (active ? 0 : 1), active ? '#38BDF8' : '#1E3A5F', bx, by, px);
    }
  } else if (state === 'working') {
    // Animated gear / code sparks around the mascot.
    const sparks: [number, number][] = [
      [1, 3],
      [14, 4],
      [2, 10],
      [13, 11],
    ];
    const [s1x, s1y] = sparks[f];
    const [s2x, s2y] = sparks[(f + 2) % 4];
    drawPx(ctx, s1x, s1y, '#34D399', bx, by, px);
    drawPx(ctx, s2x, s2y, '#A7F3D0', bx, by, px);
  } else if (state === 'waiting') {
    // High-contrast bouncing exclamation badge `!`.
    const alertY = f % 2 === 0 ? 0 : 1;
    const bg = f % 2 === 0 ? '#F59E0B' : '#D97706';
    for (let r = 0; r < 5; r++) {
      for (let c = 12; c < 16; c++) {
        drawPx(ctx, c, r + alertY, bg, bx, by, px);
      }
    }
    drawPx(ctx, 13, 1 + alertY, '#111827', bx, by, px);
    drawPx(ctx, 13, 2 + alertY, '#111827', bx, by, px);
    drawPx(ctx, 13, 4 + alertY, '#111827', bx, by, px);
  } else if (state === 'done') {
    // Green checkmark sparkles.
    const c = f % 2 === 0 ? '#4ADE80' : '#BBF7D0';
    drawPx(ctx, 12, 2, c, bx, by, px);
    drawPx(ctx, 13, 3, c, bx, by, px);
    drawPx(ctx, 14, 2, c, bx, by, px);
    drawPx(ctx, 15, 1, c, bx, by, px);
    if (f === 1 || f === 2) {
      drawPx(ctx, 1, 2, '#FDE047', bx, by, px);
      drawPx(ctx, 2, 1, '#FDE047', bx, by, px);
    }
  } else if (state === 'error') {
    const c = f % 2 === 0 ? '#EF4444' : '#FCA5A5';
    drawPx(ctx, 13, 1, c, bx, by, px);
    drawPx(ctx, 15, 1, c, bx, by, px);
    drawPx(ctx, 14, 2, c, bx, by, px);
    drawPx(ctx, 13, 3, c, bx, by, px);
    drawPx(ctx, 15, 3, c, bx, by, px);
  }

  ctx.restore();
}

// ---------------------------------------------------------------------------
// Custom mascot config persistence (`localStorage` key `'assistant_mascots'`)
// ---------------------------------------------------------------------------

export function emptyMascotConfig(): AssistantMascotConfig {
  return {
    packs: {},
    globalSprites: {},
    agentSprites: {},
  };
}

export function loadMascotConfig(): AssistantMascotConfig {
  try {
    const raw = localStorage.getItem(MASCOT_STORAGE_KEY);
    if (!raw) return emptyMascotConfig();
    const parsed = JSON.parse(raw) as Partial<AssistantMascotConfig>;
    return {
      packs: parsed?.packs && typeof parsed.packs === 'object' ? { ...parsed.packs } : {},
      globalSprites:
        parsed?.globalSprites && typeof parsed.globalSprites === 'object'
          ? { ...parsed.globalSprites }
          : {},
      agentSprites:
        parsed?.agentSprites && typeof parsed.agentSprites === 'object'
          ? { ...parsed.agentSprites }
          : {},
    };
  } catch {
    return emptyMascotConfig();
  }
}

export function saveMascotConfig(cfg: AssistantMascotConfig): void {
  localStorage.setItem(MASCOT_STORAGE_KEY, JSON.stringify(cfg));
}

export function resolveMascotPack(agent: string, cfg?: AssistantMascotConfig): MascotPackId {
  const c = cfg ?? loadMascotConfig();
  const configured = c.packs[agent];
  if (configured && configured in MASCOT_PALETTES) return configured;
  return AGENT_DEFAULT_PACK[agent] ?? 'cat';
}

export function resolveCustomSprite(
  agent: string,
  state: AgentState,
  cfg?: AssistantMascotConfig,
): string | null {
  const c = cfg ?? loadMascotConfig();
  return c.agentSprites[agent]?.[state] ?? c.globalSprites[state] ?? null;
}

/** Collects every stored image name referenced by `assistant_mascots` for pruning & backups. */
export function collectAssistantStoredImages(rawJson?: string | null): string[] {
  const names = new Set<string>();
  try {
    const raw = rawJson !== undefined ? rawJson : localStorage.getItem(MASCOT_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as Partial<AssistantMascotConfig>;
    for (const v of Object.values(parsed?.globalSprites ?? {})) {
      if (typeof v === 'string' && v) names.add(v);
    }
    for (const map of Object.values(parsed?.agentSprites ?? {})) {
      if (!map || typeof map !== 'object') continue;
      for (const v of Object.values(map)) {
        if (typeof v === 'string' && v) names.add(v);
      }
    }
  } catch {
    return [];
  }
  return [...names];
}
