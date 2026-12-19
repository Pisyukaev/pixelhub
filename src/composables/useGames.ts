import { ref } from 'vue';

import { getGamesStatus, getLiveScreenIdle, selectLcdClock } from '../api/games';
import { getLcdInfo } from '../api/system';
import type { GameId, GameSettings, GamesStatus } from '../types/games';
import { selectedIndependence } from '../types/system';
import type { ScreenConfigs } from '../types/screen';
import {
  buildCs2Screens,
  CS2_PRESET_IDS,
  CS2_WIDGETS,
  DEFAULT_CS2_PRESET,
  normalizeCs2Layout,
  presetCs2Layout,
  SAMPLE_CS2_GAME,
  type Cs2Layout,
  type Cs2PresetId,
} from '../utils/cs2Screens';
import {
  buildDota2Screens,
  DEFAULT_DOTA2_PRESET,
  DOTA2_PRESET_IDS,
  DOTA2_WIDGETS,
  normalizeLayout as normalizeDota2Layout,
  presetLayout as presetDota2Layout,
  SAMPLE_GAME as SAMPLE_DOTA2_GAME,
  SAMPLE_HERO_NAME,
  type Dota2Layout,
  type Dota2PresetId,
  type GameScreen,
} from '../utils/dota2Screens';
import { sendScreen } from '../utils/screenRender';
import { isPcMonitorPaused, loadPcMonitorSettings, pausePcMonitor, resumePcMonitor } from './usePcMonitorSend';

/**
 * Switches Times Gate screens to live game screens (Dota 2 or CS2) while a
 * match is active.
 *
 * The webview polls GSI state from Rust (`gsi.rs`). When a match starts on a
 * device with that game enabled, the dials it shows are noted
 * (`game_restore_<ip>`, so a restart mid-game can still restore them), PC
 * Monitor is paused (if its screen is used) and the game screens of the
 * device's layout are sent. During the match only screens whose background or
 * widget changed are re-sent; numbers are refreshed directly by the device.
 * Legacy `dota2_restore_<ip>` / `dota2_dials_<ip>` keys are still read and
 * cleaned up for upgrades mid-match.
 */

export const GAME_IDS: readonly GameId[] = ['dota2', 'cs2'];

const SETTINGS_PREFIX: Record<GameId, string> = {
  dota2: 'dota2_',
  cs2: 'cs2_',
};
const RESTORE_PREFIX = 'game_restore_';
const DIALS_PREFIX = 'game_dials_';
const LEGACY_RESTORE_PREFIX = 'dota2_restore_';
const LEGACY_DIALS_PREFIX = 'dota2_dials_';
const PC_MONITOR_CLOCK_ID = 625;
const POLL_MS = 1000;
const IDLE_CHECK_MS = 5000;
/** The device polls each value every 2 s; this much silence means it lost the screen. */
const LOST_AFTER_SECONDS = 15;

export interface GameDescriptor {
  id: GameId;
  label: string;
  mark: string;
  defaultPreset: string;
  presetIds: readonly string[];
  widgets: readonly string[];
  presetLayout: (preset: string) => (string | null)[];
  normalizeLayout: (layout: unknown) => (string | null)[] | null;
  buildLiveScreens: (current: GamesStatus, layout: (string | null)[]) => GameScreen[];
  buildSampleScreens: (layout: (string | null)[]) => GameScreen[];
  isPlaying: (current: GamesStatus) => boolean;
  isConnected: (current: GamesStatus) => boolean;
  error: (current: GamesStatus) => string | null;
}

export const GAMES: Record<GameId, GameDescriptor> = {
  dota2: {
    id: 'dota2',
    label: 'Dota 2',
    mark: 'D2',
    defaultPreset: DEFAULT_DOTA2_PRESET,
    presetIds: DOTA2_PRESET_IDS,
    widgets: DOTA2_WIDGETS,
    presetLayout: (p) => presetDota2Layout(p as Dota2PresetId),
    normalizeLayout: (l) => normalizeDota2Layout(l),
    buildLiveScreens: (current, layout) => {
      const heroName = current.dota2.values.dota_hero && current.dota2.values.dota_hero !== '--'
        ? current.dota2.values.dota_hero
        : '';
      return buildDota2Screens(current.dota2.game, heroName, layout as Dota2Layout);
    },
    buildSampleScreens: (layout) =>
      buildDota2Screens(SAMPLE_DOTA2_GAME, SAMPLE_HERO_NAME, layout as Dota2Layout),
    isPlaying: (current) => current.dota2.connected && current.dota2.game.active,
    isConnected: (current) => current.dota2.connected,
    error: (current) => current.dota2.error,
  },
  cs2: {
    id: 'cs2',
    label: 'Counter-Strike 2',
    mark: 'CS2',
    defaultPreset: DEFAULT_CS2_PRESET,
    presetIds: CS2_PRESET_IDS,
    widgets: CS2_WIDGETS,
    presetLayout: (p) => presetCs2Layout(p as Cs2PresetId),
    normalizeLayout: (l) => normalizeCs2Layout(l),
    buildLiveScreens: (current, layout) => buildCs2Screens(current.cs2.game, layout as Cs2Layout),
    buildSampleScreens: (layout) => buildCs2Screens(SAMPLE_CS2_GAME, layout as Cs2Layout),
    isPlaying: (current) => current.cs2.connected && current.cs2.game.active,
    isConnected: (current) => current.cs2.connected,
    error: (current) => current.cs2.error,
  },
};

/** What `game_restore_<ip>` holds while a device shows game screens. */
interface RestoreRecord {
  game?: GameId;
  /** Screens that got a game picture; missing (older versions) = all five. */
  screens?: number[];
}

interface DialSnapshot {
  device_id: number;
  lcd_independence: number;
  clocks: number[];
}

interface Session {
  gameId: GameId;
  /** Signature of the game screen on each screen index, '' if none or not sent. */
  signatures: string[];
  /** Started with "Show on device"; kept until a match ends or it is restored. */
  manual: boolean;
  /** When `deviceLostScreens` last asked Rust. */
  checkedAt: number;
}

const status = ref<GamesStatus | null>(null);
/** Device IP -> game id currently shown on that device. */
const showing = ref<Record<string, GameId>>({});

const sessions = new Map<string, Session>();
const busy = new Set<string>();
let timer: number | undefined;

function readJson<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

export function loadGameSettings(ip: string, gameId: GameId): GameSettings {
  return readJson<GameSettings>(`${SETTINGS_PREFIX[gameId]}${ip}`) ?? { enabled: false };
}

/** Saves the given fields, keeping the others. */
export function saveGameSettings(ip: string, gameId: GameId, settings: Partial<GameSettings>): void {
  localStorage.setItem(
    `${SETTINGS_PREFIX[gameId]}${ip}`,
    JSON.stringify({ ...loadGameSettings(ip, gameId), ...settings }),
  );
}

export function gamePreset(gameId: GameId, settings: GameSettings): string {
  const desc = GAMES[gameId];
  return settings.preset && desc.presetIds.includes(settings.preset) ? settings.preset : desc.defaultPreset;
}

/** The widget on each screen of the device for `gameId`. */
export function gameLayout(gameId: GameId, settings: GameSettings): (string | null)[] {
  const desc = GAMES[gameId];
  return desc.normalizeLayout(settings.screens) ?? desc.presetLayout(gamePreset(gameId, settings));
}

function isRealDotaSettingsKey(key: string): boolean {
  return (
    key.startsWith(SETTINGS_PREFIX.dota2) &&
    !key.startsWith(LEGACY_RESTORE_PREFIX) &&
    !key.startsWith(LEGACY_DIALS_PREFIX)
  );
}

function knownSettingIps(): string[] {
  const ips = new Set<string>();
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key) continue;
    if (isRealDotaSettingsKey(key)) {
      const ip = key.slice(SETTINGS_PREFIX.dota2.length);
      if (ip) ips.add(ip);
    } else if (key.startsWith(SETTINGS_PREFIX.cs2)) {
      const ip = key.slice(SETTINGS_PREFIX.cs2.length);
      if (ip) ips.add(ip);
    }
  }
  return [...ips];
}

function enabledGamesFor(ip: string): GameId[] {
  return GAME_IDS.filter((gameId) => loadGameSettings(ip, gameId).enabled);
}

function pendingRestoreIps(): string[] {
  const ips = new Set<string>();
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(RESTORE_PREFIX)) ips.add(key.slice(RESTORE_PREFIX.length));
    else if (key?.startsWith(LEGACY_RESTORE_PREFIX)) ips.add(key.slice(LEGACY_RESTORE_PREFIX.length));
  }
  return [...ips];
}

export function hasPendingGameRestore(ip: string): boolean {
  return !!(
    localStorage.getItem(`${RESTORE_PREFIX}${ip}`) ||
    localStorage.getItem(`${LEGACY_RESTORE_PREFIX}${ip}`)
  );
}

function updateShowing() {
  const next: Record<string, GameId> = {};
  for (const [ip, session] of sessions.entries()) {
    next[ip] = session.gameId;
  }
  showing.value = next;
}

function screensFor(ip: string, gameId: GameId, current: GamesStatus, useSample: boolean): GameScreen[] {
  const desc = GAMES[gameId];
  const layout = gameLayout(gameId, loadGameSettings(ip, gameId));
  return useSample ? desc.buildSampleScreens(layout) : desc.buildLiveScreens(current, layout);
}

/** Pauses PC Monitor if a game screen goes on its screen: it would draw over it. */
function pausePcMonitorUnder(ip: string, screens: GameScreen[]) {
  if (isPcMonitorPaused(ip)) return;
  const pcMonitor = loadPcMonitorSettings(ip);
  if (!pcMonitor?.enabled) return;
  if (screens.some((s) => s.config.screenIndex === pcMonitor.lcdIndex)) pausePcMonitor(ip);
}

/** Notes in `game_restore_<ip>` that the game used this screen, so it is put back. */
function markTouched(ip: string, gameId: GameId, screenIndex: number) {
  const key = `${RESTORE_PREFIX}${ip}`;
  const record = readJson<RestoreRecord>(key) ?? readJson<RestoreRecord>(`${LEGACY_RESTORE_PREFIX}${ip}`) ?? {};
  // An older record (no list) already means all screens.
  if (!record.screens) return;
  if (record.game === gameId && record.screens.includes(screenIndex)) return;
  record.game = gameId;
  if (!record.screens.includes(screenIndex)) {
    record.screens = [...record.screens, screenIndex].sort();
  }
  localStorage.setItem(key, JSON.stringify(record));
}

/** Sends the game screens whose signature changed; `signatures` is updated in place. */
async function sendChanged(ip: string, gameId: GameId, screens: GameScreen[], signatures: string[]) {
  for (const screen of screens) {
    const i = screen.config.screenIndex;
    if (signatures[i] === screen.signature) continue;
    markTouched(ip, gameId, i);
    // A screen that failed is retried on the next poll.
    signatures[i] = (await sendGameScreen(ip, gameId, screen)) ? screen.signature : '';
  }
  // A screen whose widget was removed keeps its game picture until the match ends.
  for (let i = 0; i < signatures.length; i++) {
    if (!screens.some((s) => s.config.screenIndex === i)) signatures[i] = '';
  }
}

async function sendGameScreen(ip: string, gameId: GameId, screen: GameScreen): Promise<boolean> {
  try {
    await sendScreen(ip, screen.config, screen.paint, screen.animatedBackground);
    return true;
  } catch (error) {
    console.error(`[${GAMES[gameId].label}] Failed to send screen ${screen.config.screenIndex} to ${ip}:`, error);
    return false;
  }
}

async function snapshotDials(ip: string, gameId: GameId): Promise<void> {
  const key = `${RESTORE_PREFIX}${ip}`;
  // Kept from before a restart in the middle of a match or a switch between games.
  if (hasPendingGameRestore(ip)) return;
  localStorage.setItem(key, JSON.stringify({ game: gameId, screens: [] } satisfies RestoreRecord));
  try {
    const info = await getLcdInfo(ip);
    const independence = selectedIndependence(info);
    if (independence) {
      const dials: DialSnapshot = {
        device_id: info.device_id,
        lcd_independence: independence.lcd_independence,
        clocks: independence.lcd_list.map((lcd) => lcd.lcd_clock_id),
      };
      localStorage.setItem(`${DIALS_PREFIX}${ip}`, JSON.stringify(dials));
    }
  } catch (error) {
    console.error(`[Games] Could not read the dials of ${ip}; the last known ones will be restored:`, error);
  }
}

async function start(ip: string, gameId: GameId, current: GamesStatus, manual: boolean) {
  await snapshotDials(ip, gameId);
  const useSample = manual && !GAMES[gameId].isPlaying(current);
  const screens = screensFor(ip, gameId, current, useSample);
  pausePcMonitorUnder(ip, screens);
  const signatures: string[] = [];
  await sendChanged(ip, gameId, screens, signatures);
  sessions.set(ip, { gameId, signatures, manual, checkedAt: Date.now() });
  updateShowing();
}

async function deviceLostScreens(ip: string, session: Session): Promise<boolean> {
  if (Date.now() - session.checkedAt < IDLE_CHECK_MS) return false;
  session.checkedAt = Date.now();
  try {
    const idle = await getLiveScreenIdle(ip);
    return idle.some((seconds) => seconds !== null && seconds > LOST_AFTER_SECONDS);
  } catch {
    return false;
  }
}

async function update(ip: string, session: Session, current: GamesStatus) {
  if (await deviceLostScreens(ip, session)) {
    console.warn(`[${GAMES[session.gameId].label}] ${ip} stopped fetching the game screens; sending them again`);
    session.signatures = [];
  }
  const screens = screensFor(ip, session.gameId, current, false);
  pausePcMonitorUnder(ip, screens);
  await sendChanged(ip, session.gameId, screens, session.signatures);
}

/** Puts back what the device showed before the game screens. */
async function restore(ip: string) {
  sessions.delete(ip);
  updateShowing();

  const snapshot =
    readJson<Partial<DialSnapshot>>(`${DIALS_PREFIX}${ip}`) ??
    readJson<Partial<DialSnapshot>>(`${LEGACY_DIALS_PREFIX}${ip}`);
  const record =
    readJson<RestoreRecord>(`${RESTORE_PREFIX}${ip}`) ??
    readJson<RestoreRecord>(`${LEGACY_RESTORE_PREFIX}${ip}`);
  const touched = record?.screens ?? [0, 1, 2, 3, 4];
  const configs = readJson<ScreenConfigs>(`screen_configs_${encodeURIComponent(ip)}`) ?? {};
  const hasConfig = (i: number) => !!configs[i] && (!!configs[i].image || configs[i].texts.length > 0);

  if (snapshot?.clocks && snapshot.device_id != null && snapshot.lcd_independence != null) {
    const { device_id: deviceId, lcd_independence: independence, clocks } = snapshot;
    let redrawn = false;
    for (let i = 0; i < 5; i++) {
      if (!touched.includes(i) || hasConfig(i) || !clocks[i]) continue;
      try {
        if (!redrawn) {
          const other = clocks.find((c) => c && c !== clocks[i]) ?? PC_MONITOR_CLOCK_ID;
          await selectLcdClock(ip, deviceId, independence, i, other);
          redrawn = true;
        }
        await selectLcdClock(ip, deviceId, independence, i, clocks[i]);
      } catch (error) {
        console.error(`[Games] Failed to restore the dial of screen ${i} of ${ip}:`, error);
      }
    }
  }
  for (let i = 0; i < 5; i++) {
    if (!hasConfig(i)) continue;
    try {
      await sendScreen(ip, { ...configs[i], screenIndex: i });
    } catch (error) {
      console.error(`[Games] Failed to restore screen ${i} of ${ip}:`, error);
    }
  }
  localStorage.removeItem(`${RESTORE_PREFIX}${ip}`);
  localStorage.removeItem(`${LEGACY_RESTORE_PREFIX}${ip}`);
  await resumePcMonitor(ip);
}

/** Runs `task` for a device unless one is already running for it. */
async function exclusive(ip: string, task: () => Promise<void>) {
  if (busy.has(ip)) return;
  busy.add(ip);
  try {
    await task();
  } finally {
    busy.delete(ip);
  }
}

async function tick() {
  let current: GamesStatus;
  try {
    current = await getGamesStatus();
  } catch {
    return;
  }
  status.value = current;

  const ips = new Set([...knownSettingIps(), ...sessions.keys(), ...pendingRestoreIps()]);
  for (const ip of ips) {
    const enabledGames = enabledGamesFor(ip);
    const activeGame = enabledGames.find((id) => GAMES[id].isPlaying(current)) ?? null;
    const session = sessions.get(ip);

    if (activeGame) {
      if (session && session.gameId === activeGame) {
        session.manual = false;
        void exclusive(ip, () => update(ip, session, current));
      } else {
        void exclusive(ip, async () => {
          if (session) await restore(ip);
          await start(ip, activeGame, current, false);
        });
      }
    } else if (session?.manual) {
      // Keep manual preview on device until restored or a real match starts.
      continue;
    } else if (session || hasPendingGameRestore(ip)) {
      void exclusive(ip, () => restore(ip));
    }
  }
}

/** Starts watching for matches; called once from App.vue. */
export function startGamesWatcher(): void {
  if (timer !== undefined) return;
  void tick();
  timer = window.setInterval(tick, POLL_MS);
}

/** Sends the game screens now (with live or sample values), until `restoreDeviceScreens`. */
export async function showGameScreens(ip: string, gameId: GameId): Promise<void> {
  const current = status.value ?? (await getGamesStatus());
  await exclusive(ip, async () => {
    const existing = sessions.get(ip);
    if (existing && existing.gameId !== gameId) {
      await restore(ip);
    }
    await start(ip, gameId, current, true);
  });
}

export async function restoreDeviceScreens(ip: string): Promise<void> {
  await exclusive(ip, () => restore(ip));
}

/** The device moved to another IP (useDeviceMoves.ts); its saved state already moved with it. */
export function forgetGameDevice(ip: string): void {
  if (!sessions.delete(ip)) return;
  updateShowing();
}

export function useGames() {
  return { status, showing };
}

// Dev only: an edit re-runs this module; stop the old poller and start the new one.
if (import.meta.hot) {
  import.meta.hot.dispose((data) => {
    data.running = timer !== undefined;
    window.clearInterval(timer);
  });
  if (import.meta.hot.data.running) startGamesWatcher();
}
