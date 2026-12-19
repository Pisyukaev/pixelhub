import type { Cs2Game } from '../types/games';
import { cs2WeaponImageUrl } from './cs2WeaponImages';
import {
  drawBarTrack,
  drawTrimmedContainInto,
  type GameScreen,
  label,
  live,
  loadUrl,
  normalizeLayout as normalizeGameLayout,
  roundRect,
  sameLayout,
  verticalGradient,
} from './gameScreenCanvas';
import { SCREEN_SIZE, type ScreenPainter } from './screenRender';

export type { GameScreen };
export { sameLayout };

/**
 * The Times Gate screens shown during a Counter-Strike 2 match. Each screen
 * shows one widget, chosen per device (a preset, then single screens changed):
 *   vitals  (HP, armor, helmet / defuse kit badges)
 *   weapon  (weapon silhouette, name, ammo)
 *   money   (money, equipment value, phase / defuse kit)
 *   kda     (kills / deaths / assists, MVPs, score, round kills)
 *   match   (CT vs T score, round, map, timer, vivid C4 alert states)
 *   bomb    (dedicated round timer & bomb state)
 *   score   (big CT vs T score with map & round)
 *
 * Font 20 on Times Gate renders digits only (letters and `$` are dropped), so
 * every Font 20 live placeholder is strictly numeric and `$` is painted on
 * the canvas background where needed.
 */

const COLORS = {
  ct: '#60A5FA',
  ctDark: '#1E3A5F',
  t: '#FBBF24',
  tDark: '#5C3A0E',
  hp: '#5BE36B',
  hpBar: '#228B36',
  hpLow: '#FF5A5A',
  hpLowBar: '#C0392B',
  armor: '#60A5FA',
  armorBar: '#1E66C8',
  money: '#5BE36B',
  moneyDim: '#86EFAC',
  kills: '#5BE36B',
  deaths: '#FF5A5A',
  assists: '#58A8FF',
  mvp: '#FBBF24',
  muted: '#8A96A8',
  bombAlert: '#FF5A5A',
  defuseAlert: '#38BDF8',
};

function drawBadge(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  w: number,
  h: number,
  fill: string,
  border: string,
  textColor: string,
) {
  roundRect(ctx, x, y, w, h, 3);
  ctx.fillStyle = fill;
  ctx.fill();
  ctx.strokeStyle = border;
  ctx.lineWidth = 1;
  ctx.stroke();
  label(ctx, text, x + w / 2, y + 3, textColor, 7, 'center');
}

function drawWeaponSilhouette(
  ctx: CanvasRenderingContext2D,
  weapon: string,
  weaponType: string | null,
) {
  ctx.save();
  ctx.translate(64, 38);
  ctx.fillStyle = '#E2E8F0';
  ctx.strokeStyle = '#94A3B8';
  ctx.lineWidth = 1;

  const w = weapon.toLowerCase();
  const t = (weaponType ?? '').toLowerCase();

  if (w.includes('c4') || t === 'c4') {
    roundRect(ctx, -20, -13, 40, 26, 3);
    ctx.fillStyle = '#334155';
    ctx.fill();
    ctx.strokeStyle = '#F59E0B';
    ctx.stroke();
    ctx.fillStyle = '#EF4444';
    ctx.fillRect(-13, -7, 26, 8);
    ctx.fillStyle = '#0F172A';
    for (let r = 0; r < 2; r++) {
      for (let c = 0; c < 3; c++) {
        ctx.fillRect(-10 + c * 8, 4 + r * 4, 5, 2.5);
      }
    }
  } else if (t === 'knife' || w.includes('knife') || w.includes('bayonet')) {
    ctx.beginPath();
    ctx.moveTo(-36, 4);
    ctx.lineTo(-14, 0);
    ctx.lineTo(38, -10);
    ctx.lineTo(24, 5);
    ctx.lineTo(-14, 7);
    ctx.lineTo(-34, 11);
    ctx.closePath();
    ctx.fill();
    ctx.fillStyle = '#64748B';
    ctx.fillRect(-18, -3, 5, 13);
  } else if (t === 'grenade' || w.includes('flash') || w.includes('smoke') || w.includes('grenade') || w.includes('molotov') || w.includes('decoy')) {
    roundRect(ctx, -9, -10, 18, 24, 6);
    ctx.fillStyle = w.includes('molotov') || w.includes('inc') ? '#F97316'
      : w.includes('smoke') ? '#94A3B8'
      : w.includes('flash') ? '#38BDF8'
      : '#65A30D';
    ctx.fill();
    ctx.fillStyle = '#CBD5E1';
    ctx.fillRect(-5, -15, 10, 6);
    ctx.beginPath();
    ctx.arc(8, -12, 4, 0, Math.PI * 2);
    ctx.stroke();
  } else if (t === 'sniperrifle' || w.includes('awp') || w.includes('ssg08') || w.includes('scar20') || w.includes('g3sg1')) {
    // Stock + body + long barrel + scope
    ctx.fillRect(-48, -1, 18, 8);
    ctx.fillRect(-30, -3, 30, 8);
    ctx.fillRect(0, -1, 48, 3);
    ctx.fillRect(-14, 5, 7, 10);
    ctx.fillRect(-20, -10, 26, 5);
    ctx.fillRect(-16, -5, 3, 2);
    ctx.fillRect(0, -5, 3, 2);
  } else if (t === 'pistol' || w.includes('deagle') || w.includes('glock') || w.includes('usp') || w.includes('p250') || w.includes('tec9') || w.includes('fiveseven') || w.includes('cz75') || w.includes('hkp2000') || w.includes('revolver') || w.includes('elite')) {
    // Slide + frame + grip (+ suppressor for USP-S)
    ctx.fillRect(-20, -9, 32, 8);
    if (w.includes('silencer')) ctx.fillRect(12, -7, 16, 4);
    ctx.fillRect(-18, -1, 20, 4);
    ctx.beginPath();
    ctx.moveTo(-18, 2);
    ctx.lineTo(-7, 2);
    ctx.lineTo(-10, 15);
    ctx.lineTo(-22, 15);
    ctx.closePath();
    ctx.fill();
  } else {
    // Rifle / SMG / Shotgun / LMG silhouette
    const isSilenced = w.includes('silencer') || w.includes('mp5sd');
    const isAk = w.includes('ak47');
    ctx.beginPath();
    // Stock
    ctx.moveTo(-44, 0);
    ctx.lineTo(-26, -3);
    ctx.lineTo(-26, 5);
    ctx.lineTo(-42, 10);
    ctx.closePath();
    ctx.fill();
    // Receiver
    ctx.fillRect(-26, -5, 36, 10);
    // Top rail / handle
    ctx.fillRect(-18, -9, 20, 4);
    // Handguard + barrel
    ctx.fillRect(10, -4, 18, 6);
    ctx.fillRect(28, -2, isSilenced ? 22 : 16, isSilenced ? 4 : 3);
    // Pistol grip
    ctx.beginPath();
    ctx.moveTo(-22, 5);
    ctx.lineTo(-15, 5);
    ctx.lineTo(-18, 15);
    ctx.lineTo(-25, 15);
    ctx.closePath();
    ctx.fill();
    // Magazine
    ctx.beginPath();
    ctx.moveTo(-4, 5);
    ctx.lineTo(4, 5);
    ctx.lineTo(isAk ? 10 : 6, 16);
    ctx.lineTo(isAk ? 2 : -2, 16);
    ctx.closePath();
    ctx.fill();
  }
  ctx.restore();
}

function drawBombIcon(ctx: CanvasRenderingContext2D, cx: number, cy: number, color: string) {
  ctx.save();
  roundRect(ctx, cx - 18, cy - 11, 36, 22, 3);
  ctx.fillStyle = '#1E293B';
  ctx.fill();
  ctx.strokeStyle = color;
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.fillStyle = color;
  ctx.fillRect(cx - 12, cy - 6, 24, 6);
  ctx.fillStyle = '#94A3B8';
  for (let c = 0; c < 3; c++) {
    ctx.fillRect(cx - 9 + c * 7, cy + 3, 4, 4);
  }
  ctx.restore();
}

function vitalsScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const lowHp = game.health <= 25;
  const hpColor = lowHp ? COLORS.hpLow : COLORS.hp;
  const hpBarColor = lowHp ? COLORS.hpLowBar : COLORS.hpBar;
  const teamAccent = game.team === 'CT' ? COLORS.ct : game.team === 'T' ? COLORS.t : '#475569';

  const paint: ScreenPainter = (ctx) => {
    verticalGradient(ctx, lowHp ? '#2A0B0B' : '#0E1B16', '#05080B', 0, 66);
    verticalGradient(ctx, '#0C1729', '#05080B', 66, SCREEN_SIZE);
    ctx.fillStyle = teamAccent;
    ctx.fillRect(0, 0, SCREEN_SIZE, 3);

    label(ctx, 'HEALTH', 8, 9, hpColor, 8, 'left');
    drawBarTrack(
      ctx,
      6,
      44,
      116,
      14,
      lowHp ? 'rgba(192,57,43,0.2)' : 'rgba(34,139,54,0.18)',
      lowHp ? 'rgba(255,90,90,0.45)' : 'rgba(91,227,107,0.45)',
    );

    label(ctx, 'ARMOR', 8, 68, COLORS.armor, 8, 'left');
    if (game.helmet) {
      drawBadge(ctx, 'HELM', 64, 82, 27, 13, 'rgba(59,130,246,0.22)', 'rgba(96,165,250,0.65)', '#BFDBFE');
    }
    if (game.defusekit) {
      drawBadge(ctx, 'KIT', 94, 82, 26, 13, 'rgba(6,182,212,0.22)', 'rgba(34,211,238,0.65)', '#A5F3FC');
    }
    drawBarTrack(ctx, 6, 102, 116, 14, 'rgba(30,102,200,0.18)', 'rgba(96,165,250,0.45)');
  };

  return {
    paint,
    signature: `vitals:${game.team ?? ''}:${lowHp}:${game.helmet}:${game.defusekit}`,
    config: {
      screenIndex,
      textIds: [],
      texts: [
        live(1, '{cs2_hp}', 8, 22, '#FFFFFF', 20),
        live(2, '{cs2_hp_bar}', 6, 44, hpBarColor, 4),
        live(3, '{cs2_armor}', 8, 80, '#BFDBFE', 20),
        live(4, '{cs2_armor_bar}', 6, 102, COLORS.armorBar, 4),
      ],
    },
  };
}

function weaponScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const hasAmmo = game.ammo_clip !== null;
  const paint: ScreenPainter = async (ctx) => {
    verticalGradient(ctx, '#182130', '#06090F');
    const spot = ctx.createRadialGradient(64, 30, 4, 64, 30, 58);
    spot.addColorStop(0, 'rgba(185, 210, 245, 0.32)');
    spot.addColorStop(1, 'rgba(185, 210, 245, 0)');
    ctx.fillStyle = spot;
    ctx.fillRect(0, 0, SCREEN_SIZE, 62);

    const imageUrl = cs2WeaponImageUrl(game.weapon);
    const img = imageUrl ? await loadUrl(imageUrl) : null;
    if (img) {
      ctx.save();
      ctx.filter = 'brightness(1.22) contrast(1.06) drop-shadow(0 2px 4px rgba(0,0,0,0.65))';
      drawTrimmedContainInto(ctx, img, 4, 3, 120, 52);
      ctx.restore();
    } else {
      label(ctx, 'WEAPON', 8, 7, COLORS.muted, 8, 'left');
      drawWeaponSilhouette(ctx, game.weapon, game.weapon_type);
    }

    ctx.fillStyle = 'rgba(255,255,255,0.12)';
    ctx.fillRect(8, 76, 112, 1);
    label(ctx, hasAmmo ? 'AMMO' : 'STATUS', 8, 82, COLORS.muted, 8, 'left');
  };

  return {
    paint,
    signature: `weapon:${game.weapon}:${game.weapon_type ?? ''}:${hasAmmo}`,
    config: {
      screenIndex,
      textIds: [],
      texts: hasAmmo
        ? [
            live(1, '{cs2_weapon}', 8, 57, '#FFFFFF', 32),
            live(2, '{cs2_ammo_clip}', 8, 95, '#FBBF24', 20),
            live(3, '/ {cs2_ammo_reserve}', 36, 98, '#CBD5E1', 4),
          ]
        : [
            live(1, '{cs2_weapon}', 8, 57, '#FFFFFF', 32),
            live(2, '{cs2_phase}', 8, 96, '#94A3B8', 4),
          ],
    },
  };
}

function moneyScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const paint: ScreenPainter = (ctx) => {
    const bg = ctx.createRadialGradient(28, 30, 6, 56, 56, 110);
    bg.addColorStop(0, '#143B27');
    bg.addColorStop(1, '#050B08');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);

    // Dollar emblem.
    ctx.beginPath();
    ctx.arc(22, 22, 13, 0, Math.PI * 2);
    ctx.fillStyle = '#1E5B3B';
    ctx.fill();
    ctx.lineWidth = 1.5;
    ctx.strokeStyle = COLORS.money;
    ctx.stroke();
    label(ctx, '$', 22, 14, COLORS.money, 15, 'center');

    label(ctx, 'MONEY', 42, 17, COLORS.moneyDim, 9, 'left');
    // Static '$' in front of digits-only Font 20 `{cs2_money}`.
    label(ctx, '$', 8, 44, COLORS.money, 13, 'left');

    ctx.fillStyle = 'rgba(134,239,172,0.28)';
    ctx.fillRect(8, 69, 112, 1);
    label(ctx, 'EQUIPMENT', 8, 76, COLORS.muted, 8, 'left');
    label(ctx, '$', 8, 90, '#CBD5E1', 11, 'left');

    if (game.defusekit) {
      drawBadge(ctx, 'KIT', 92, 106, 28, 14, 'rgba(6,182,212,0.24)', 'rgba(34,211,238,0.7)', '#A5F3FC');
    }
  };

  return {
    paint,
    signature: `money:${game.defusekit}`,
    config: {
      screenIndex,
      textIds: [],
      texts: [
        live(1, '{cs2_money}', 22, 43, COLORS.money, 20),
        live(2, '{cs2_equip}', 19, 88, '#FFFFFF', 4),
        live(3, '{cs2_phase}', 8, 105, '#FCD34D', 4),
      ],
    },
  };
}

function kdaScreen(screenIndex: number): GameScreen {
  const columns = [
    { title: 'KILLS', color: COLORS.kills, key: 'cs2_kills' },
    { title: 'DEATHS', color: COLORS.deaths, key: 'cs2_deaths' },
    { title: 'ASSISTS', color: COLORS.assists, key: 'cs2_assists' },
  ];
  const colWidth = 42;
  const x0 = (SCREEN_SIZE - 3 * colWidth) / 2;

  const paint: ScreenPainter = (ctx) => {
    verticalGradient(ctx, '#151C2C', '#06080D');
    columns.forEach((col, i) => {
      const x = x0 + i * colWidth;
      ctx.fillStyle = col.color;
      ctx.fillRect(x + 8, 6, colWidth - 16, 2);
      label(ctx, col.title, x + colWidth / 2, 11, col.color, 8);
    });
    ctx.fillStyle = 'rgba(255,255,255,0.12)';
    ctx.fillRect(x0 + colWidth, 12, 1, 32);
    ctx.fillRect(x0 + 2 * colWidth, 12, 1, 32);
    ctx.fillRect(10, 50, 108, 1);
  };

  return {
    paint,
    signature: 'kda',
    config: {
      screenIndex,
      textIds: [],
      texts: [
        ...columns.map((col, i) =>
          live(i + 1, `{${col.key}}`, x0 + i * colWidth + 11, 26, '#FFFFFF', 20)),
        live(4, 'MVP {cs2_mvps}', 10, 58, COLORS.mvp, 4),
        live(5, 'Score {cs2_score}', 10, 78, '#FFFFFF', 4),
        live(6, 'Round K {cs2_round_kills}', 10, 98, COLORS.kills, 4),
      ],
    },
  };
}

function paintTeamBanner(ctx: CanvasRenderingContext2D, team: string | null, height: number) {
  const half = (x: number, top: string, bottom: string) => {
    const g = ctx.createLinearGradient(0, 0, 0, height);
    g.addColorStop(0, top);
    g.addColorStop(1, bottom);
    ctx.fillStyle = g;
    ctx.fillRect(x, 0, 64, height);
  };
  half(0, '#1D4E89', '#0B1D33');
  half(64, '#9A5B13', '#2A1805');
  label(ctx, 'CT', 32, 6, COLORS.ct, 9);
  label(ctx, 'T', 96, 6, COLORS.t, 9);
  if (team === 'CT' || team === 'T') {
    const x = team === 'CT' ? 0 : 64;
    ctx.fillStyle = team === 'CT' ? COLORS.ct : COLORS.t;
    ctx.fillRect(x + 12, height - 4, 40, 3);
  }
  label(ctx, ':', 64, Math.round(height * 0.36), 'rgba(255,255,255,0.6)', 14);
}

function bombMood(state: string | null): { top: string; bottom: string; accent: string; heading: string } | null {
  switch (state) {
    case 'planted':
      return { top: '#8B1A1A', bottom: '#2B0606', accent: '#FCA5A5', heading: 'C4 PLANTED' };
    case 'defusing':
      return { top: '#0E7490', bottom: '#082F49', accent: '#67E8F9', heading: 'DEFUSING' };
    case 'defused':
      return { top: '#14532D', bottom: '#052E16', accent: '#86EFAC', heading: 'DEFUSED' };
    case 'exploded':
      return { top: '#9A3412', bottom: '#270A03', accent: '#FDBA74', heading: 'EXPLODED' };
    default:
      return null;
  }
}

function matchScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const team = game.team === 'CT' || game.team === 'T' ? game.team : null;
  const mood = bombMood(game.bomb_state);

  const paint: ScreenPainter = (ctx) => {
    ctx.fillStyle = '#07090D';
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
    paintTeamBanner(ctx, team, 56);
    if (mood) {
      verticalGradient(ctx, mood.top, mood.bottom, 56, SCREEN_SIZE);
      ctx.fillStyle = mood.accent;
      ctx.fillRect(0, 56, SCREEN_SIZE, 2);
      label(ctx, mood.heading, 64, 63, mood.accent, 10);
    } else {
      ctx.fillStyle = 'rgba(255,255,255,0.12)';
      ctx.fillRect(0, 56, SCREEN_SIZE, 1);
    }
  };

  return {
    paint,
    signature: `match:${team ?? ''}:${game.bomb_state ?? ''}`,
    config: {
      screenIndex,
      textIds: [],
      texts: mood
        ? [
            live(1, '{cs2_ct}', 25, 24, '#FFFFFF', 20),
            live(2, '{cs2_t}', 89, 24, '#FFFFFF', 20),
            live(3, '{cs2_timer}', 46, 82, '#FFFFFF', 32),
            live(4, '{cs2_map}', 10, 105, mood.accent, 4),
          ]
        : [
            live(1, '{cs2_ct}', 25, 24, '#FFFFFF', 20),
            live(2, '{cs2_t}', 89, 24, '#FFFFFF', 20),
            live(3, 'R{cs2_round}', 10, 62, COLORS.muted, 4),
            live(4, '{cs2_phase}', 50, 62, COLORS.t, 4),
            live(5, '{cs2_timer}', 46, 82, '#FFFFFF', 32),
            live(6, '{cs2_map}', 10, 105, '#CBD5E1', 4),
          ],
    },
  };
}

function bombScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const mood = bombMood(game.bomb_state);
  const accent = mood?.accent ?? '#94A3B8';

  const paint: ScreenPainter = async (ctx) => {
    if (mood) {
      verticalGradient(ctx, mood.top, mood.bottom);
    } else {
      const bg = ctx.createRadialGradient(64, 52, 8, 64, 64, 96);
      bg.addColorStop(0, '#1C2434');
      bg.addColorStop(1, '#05070B');
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
    }
    const c4Url = cs2WeaponImageUrl('weapon_c4');
    const c4Img = c4Url ? await loadUrl(c4Url) : null;
    if (c4Img) {
      ctx.save();
      ctx.filter = 'brightness(1.12) drop-shadow(0 2px 4px rgba(0,0,0,0.65))';
      drawTrimmedContainInto(ctx, c4Img, 24, 3, 80, 38);
      ctx.restore();
    } else {
      drawBombIcon(ctx, 64, 24, accent);
    }
    ctx.fillStyle = 'rgba(255,255,255,0.16)';
    ctx.fillRect(14, 43, 100, 1);
    ctx.fillRect(14, 94, 100, 1);
  };

  return {
    paint,
    signature: `bomb:${game.bomb_state ?? ''}`,
    config: {
      screenIndex,
      textIds: [],
      texts: [
        live(1, '{cs2_phase}', 14, 49, accent, 4),
        live(2, '{cs2_timer}', 42, 68, '#FFFFFF', 32),
        live(3, 'R{cs2_round} {cs2_map}', 14, 102, '#CBD5E1', 4),
      ],
    },
  };
}

function scoreScreen(game: Cs2Game, screenIndex: number): GameScreen {
  const team = game.team === 'CT' || game.team === 'T' ? game.team : null;
  const paint: ScreenPainter = (ctx) => {
    ctx.fillStyle = '#07090D';
    ctx.fillRect(0, 0, SCREEN_SIZE, SCREEN_SIZE);
    paintTeamBanner(ctx, team, 76);
    ctx.fillStyle = 'rgba(255,255,255,0.14)';
    ctx.fillRect(0, 76, SCREEN_SIZE, 1);
  };

  return {
    paint,
    signature: `score:${team ?? ''}`,
    config: {
      screenIndex,
      textIds: [],
      texts: [
        live(1, '{cs2_ct}', 25, 34, '#FFFFFF', 20),
        live(2, '{cs2_t}', 89, 34, '#FFFFFF', 20),
        live(3, '{cs2_map}', 10, 82, '#FFFFFF', 4),
        live(4, 'R{cs2_round}', 10, 102, COLORS.muted, 4),
        live(5, '{cs2_phase}', 50, 102, COLORS.t, 4),
      ],
    },
  };
}

/** What a CS2 screen can show. `null` in a layout keeps the screen as it is. */
export const CS2_WIDGETS = ['vitals', 'weapon', 'money', 'kda', 'match', 'bomb', 'score'] as const;
export type Cs2WidgetId = (typeof CS2_WIDGETS)[number];
export type Cs2Layout = (Cs2WidgetId | null)[];

export const CS2_PRESETS = {
  default: ['vitals', 'weapon', 'money', 'kda', 'match'],
  combat: ['vitals', 'weapon', 'kda', 'bomb', 'score'],
  economy: ['vitals', 'money', 'weapon', 'kda', 'match'],
  minimal: ['vitals', null, null, null, 'match'],
} as const satisfies Record<string, readonly (Cs2WidgetId | null)[]>;
export type Cs2PresetId = keyof typeof CS2_PRESETS;
export const CS2_PRESET_IDS = Object.keys(CS2_PRESETS) as Cs2PresetId[];
export const DEFAULT_CS2_PRESET: Cs2PresetId = 'default';

export function presetCs2Layout(preset: Cs2PresetId): Cs2Layout {
  return [...(CS2_PRESETS[preset] ?? CS2_PRESETS.default)];
}

export function normalizeCs2Layout(layout: unknown): Cs2Layout | null {
  return normalizeGameLayout(layout, CS2_WIDGETS);
}

function buildWidget(widget: Cs2WidgetId, game: Cs2Game, screenIndex: number): GameScreen {
  switch (widget) {
    case 'vitals': return vitalsScreen(game, screenIndex);
    case 'weapon': return weaponScreen(game, screenIndex);
    case 'money': return moneyScreen(game, screenIndex);
    case 'kda': return kdaScreen(screenIndex);
    case 'match': return matchScreen(game, screenIndex);
    case 'bomb': return bombScreen(game, screenIndex);
    case 'score': return scoreScreen(game, screenIndex);
  }
}

export function buildCs2Screens(
  game: Cs2Game,
  layout: Cs2Layout = presetCs2Layout(DEFAULT_CS2_PRESET),
): GameScreen[] {
  const screens: GameScreen[] = [];
  layout.slice(0, 5).forEach((widget, i) => {
    if (!widget) return;
    const screen = buildWidget(widget, game, i);
    screens.push({ ...screen, signature: `${widget}|${screen.signature}` });
  });
  return screens;
}

export const SAMPLE_CS2_GAME: Cs2Game = {
  active: true,
  map_name: 'de_mirage',
  map_phase: 'live',
  round: 11,
  round_phase: 'live',
  round_win_team: null,
  ct_score: 7,
  t_score: 4,
  team: 'CT',
  health: 82,
  armor: 95,
  helmet: true,
  defusekit: true,
  flashed: 0,
  money: 4350,
  equip_value: 5100,
  round_kills: 2,
  round_killhs: 1,
  kills: 14,
  deaths: 8,
  assists: 3,
  mvps: 2,
  score: 31,
  weapon: 'weapon_m4a1_silencer',
  weapon_type: 'Rifle',
  ammo_clip: 16,
  ammo_clip_max: 20,
  ammo_reserve: 60,
  bomb_state: null,
  timer_phase: 'live',
  timer_seconds: 85,
};
