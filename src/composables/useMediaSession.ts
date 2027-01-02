import { ref } from 'vue';

import { getLiveScreenIdle } from '../api/games';
import { getMediaSession } from '../api/media';
import type { MediaSessionInfo, MediaSettings } from '../types/media';
import type { ScreenConfigs } from '../types/screen';
import { buildMediaScreen, SAMPLE_MEDIA_SESSION } from '../utils/mediaScreen';
import { sendScreen } from '../utils/screenRender';
import { gameLayout, loadGameSettings, useGames } from './useGames';
import { isScreenUsedByAssistant } from './useAssistants';
import {
  loadPcMonitorSettings,
  pausePcMonitor,
  reactivatePcMonitor,
  resumePcMonitor,
} from './usePcMonitorSend';
import { hasCustomContent, restoreDialsForScreens } from './useScreenProfiles';

/**
 * Watches the Windows media session (SMTC) and shows a "Now playing" screen on
 * the chosen Times Gate slot (#43).
 *
 * Polling only runs when at least one device enables Now Playing, `MediaView`
 * is mounted, a manual preview is active, or a previous screen still needs
 * restoring after a restart.
 */

export const MEDIA_SETTINGS_PREFIX = 'media_';
export const MEDIA_RESTORE_PREFIX = 'media_restore_';
export const MEDIA_DIALS_PREFIX = 'media_dials_';

export const DEFAULT_MEDIA_SETTINGS: MediaSettings = {
  enabled: false,
  screenIndex: 4,
  onlyWhilePlaying: true,
  showText: true,
};

const POLL_MS = 1000;
const HIDE_GRACE_MS = 4000;
const IDLE_CHECK_MS = 5000;
/** Device polls live values every 2 s; longer silence means it lost the screen. */
const LOST_AFTER_SECONDS = 15;
const PAUSE_REASON = 'media';

interface RestoreRecord {
  screenIndex: number;
}

interface MediaScreenSession {
  screenIndex: number;
  signature: string;
  manual: boolean;
  checkedAt: number;
}

const session = ref<MediaSessionInfo | null>(null);
/** Device IP -> screen index currently showing Now Playing. */
const showing = ref<Record<string, number>>({});
/** Bumped whenever settings are saved so views stay reactive. */
export const mediaSettingsRevision = ref(0);

const activeSessions = new Map<string, MediaScreenSession>();
const hideTimers = new Map<string, number>();
const busy = new Set<string>();
let timer: number | undefined;
let viewSubscribers = 0;
let lastCoverHash: string | null = null;
let lastThumbnail: string | null = null;

function readJson<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

export function loadMediaSettings(ip: string): MediaSettings {
  const raw = readJson<Partial<MediaSettings>>(`${MEDIA_SETTINGS_PREFIX}${ip}`);
  const screenIndex =
    typeof raw?.screenIndex === 'number' && raw.screenIndex >= 0 && raw.screenIndex <= 4
      ? Math.floor(raw.screenIndex)
      : DEFAULT_MEDIA_SETTINGS.screenIndex;
  return {
    enabled: Boolean(raw?.enabled),
    screenIndex,
    onlyWhilePlaying: raw?.onlyWhilePlaying ?? DEFAULT_MEDIA_SETTINGS.onlyWhilePlaying,
    showText: raw?.showText ?? DEFAULT_MEDIA_SETTINGS.showText,
  };
}

export function saveMediaSettings(ip: string, patch: Partial<MediaSettings>): void {
  const next: MediaSettings = { ...loadMediaSettings(ip), ...patch };
  next.screenIndex = Math.max(0, Math.min(4, Math.floor(next.screenIndex)));
  localStorage.setItem(`${MEDIA_SETTINGS_PREFIX}${ip}`, JSON.stringify(next));
  mediaSettingsRevision.value++;
}

function knownMediaIps(): string[] {
  const ips: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(MEDIA_SETTINGS_PREFIX)) continue;
    if (key.startsWith(MEDIA_RESTORE_PREFIX) || key.startsWith(MEDIA_DIALS_PREFIX)) continue;
    const ip = key.slice(MEDIA_SETTINGS_PREFIX.length);
    if (ip) ips.push(ip);
  }
  return ips;
}

function pendingRestoreIps(): string[] {
  const ips: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(MEDIA_RESTORE_PREFIX)) continue;
    const ip = key.slice(MEDIA_RESTORE_PREFIX.length);
    if (ip) ips.push(ip);
  }
  return ips;
}

export function hasPendingMediaRestore(ip: string): number | null {
  const rec = readJson<RestoreRecord>(`${MEDIA_RESTORE_PREFIX}${ip}`);
  return typeof rec?.screenIndex === 'number' && rec.screenIndex >= 0 && rec.screenIndex <= 4
    ? rec.screenIndex
    : null;
}

export function isMediaShowingOnScreen(ip: string, screenIndex: number): boolean {
  return showing.value[ip] === screenIndex;
}

function updateShowing() {
  const next: Record<string, number> = {};
  for (const [ip, s] of activeSessions.entries()) {
    next[ip] = s.screenIndex;
  }
  showing.value = next;
}

function isScreenUsedByGame(ip: string, screenIndex: number): boolean {
  const activeGame = useGames().showing.value[ip];
  if (!activeGame) return false;
  const layout = gameLayout(activeGame, loadGameSettings(ip, activeGame));
  return layout[screenIndex] !== null && layout[screenIndex] !== undefined;
}

function shouldPollMedia(): boolean {
  if (viewSubscribers > 0) return true;
  if (activeSessions.size > 0) return true;
  if (pendingRestoreIps().length > 0) return true;
  return knownMediaIps().some((ip) => loadMediaSettings(ip).enabled);
}

function clearHideTimer(ip: string) {
  const existing = hideTimers.get(ip);
  if (existing !== undefined) {
    window.clearTimeout(existing);
    hideTimers.delete(ip);
  }
}

function scheduleHide(ip: string) {
  if (hideTimers.has(ip)) return;
  const id = window.setTimeout(() => {
    hideTimers.delete(ip);
    void exclusive(ip, () => restore(ip));
  }, HIDE_GRACE_MS);
  hideTimers.set(ip, id);
}

function mergeSession(raw: MediaSessionInfo): MediaSessionInfo {
  if (raw.thumbnail_unchanged && raw.cover_hash && raw.cover_hash === lastCoverHash) {
    return { ...raw, thumbnail: lastThumbnail };
  }
  lastCoverHash = raw.cover_hash;
  lastThumbnail = raw.thumbnail;
  return raw;
}

function pausePcMonitorIfNeeded(ip: string, screenIndex: number) {
  const pcMonitor = loadPcMonitorSettings(ip);
  if (pcMonitor?.enabled && pcMonitor.lcdIndex === screenIndex) {
    pausePcMonitor(ip, PAUSE_REASON);
  }
}

function readScreenConfigs(ip: string): ScreenConfigs {
  return readJson<ScreenConfigs>(`screen_configs_${encodeURIComponent(ip)}`) ?? {};
}

async function sendMediaToDevice(
  ip: string,
  screenIndex: number,
  info: MediaSessionInfo,
  showText: boolean,
  manual: boolean,
): Promise<void> {
  const prev = activeSessions.get(ip);
  if (prev && prev.screenIndex !== screenIndex) {
    await restore(ip);
  }

  localStorage.setItem(`${MEDIA_RESTORE_PREFIX}${ip}`, JSON.stringify({ screenIndex } satisfies RestoreRecord));
  pausePcMonitorIfNeeded(ip, screenIndex);

  const screen = buildMediaScreen(info, screenIndex, showText);
  try {
    await sendScreen(ip, screen.config, screen.paint);
    activeSessions.set(ip, {
      screenIndex,
      signature: screen.signature,
      manual,
      checkedAt: Date.now(),
    });
    updateShowing();
  } catch (error) {
    console.error(`[Media] Failed to send screen ${screenIndex} to ${ip}:`, error);
  }
}

async function deviceLostScreen(ip: string, current: MediaScreenSession): Promise<boolean> {
  if (Date.now() - current.checkedAt < IDLE_CHECK_MS) return false;
  current.checkedAt = Date.now();
  try {
    const idle = await getLiveScreenIdle(ip);
    const seconds = idle[current.screenIndex];
    return seconds !== null && seconds > LOST_AFTER_SECONDS;
  } catch {
    return false;
  }
}

async function restore(ip: string): Promise<void> {
  clearHideTimer(ip);
  const current = activeSessions.get(ip);
  const savedIdx = hasPendingMediaRestore(ip);
  const screenIndex = current?.screenIndex ?? savedIdx;

  activeSessions.delete(ip);
  updateShowing();

  if (screenIndex === null) {
    localStorage.removeItem(`${MEDIA_RESTORE_PREFIX}${ip}`);
    await resumePcMonitor(ip, PAUSE_REASON);
    return;
  }

  // If a game or assistant owns the device right now, don't overwrite its screen with dials.
  if (isScreenUsedByGame(ip, screenIndex) || isScreenUsedByAssistant(ip, screenIndex)) {
    localStorage.removeItem(`${MEDIA_RESTORE_PREFIX}${ip}`);
    await resumePcMonitor(ip, PAUSE_REASON);
    return;
  }

  const configs = readScreenConfigs(ip);
  const pcMonitor = loadPcMonitorSettings(ip);
  const hasPcMonitorHere = Boolean(pcMonitor?.enabled && pcMonitor.lcdIndex === screenIndex);

  if (hasCustomContent(configs[screenIndex])) {
    try {
      await sendScreen(ip, { ...configs[screenIndex], screenIndex });
    } catch (error) {
      console.error(`[Media] Failed to restore custom screen ${screenIndex} on ${ip}:`, error);
    }
    await resumePcMonitor(ip, PAUSE_REASON);
  } else if (hasPcMonitorHere) {
    await resumePcMonitor(ip, PAUSE_REASON);
  } else {
    await restoreDialsForScreens(ip, [screenIndex]);
    // Re-send any other screens that have custom content (Times Gate redraws dials).
    for (let i = 0; i < 5; i++) {
      if (i === screenIndex || !hasCustomContent(configs[i])) continue;
      if (isScreenUsedByGame(ip, i) || isScreenUsedByAssistant(ip, i)) continue;
      try {
        await sendScreen(ip, { ...configs[i], screenIndex: i });
      } catch (error) {
        console.error(`[Media] Failed to re-send screen ${i} on ${ip}:`, error);
      }
    }
    await resumePcMonitor(ip, PAUSE_REASON);
    if (pcMonitor?.enabled && pcMonitor.lcdIndex !== screenIndex) {
      await reactivatePcMonitor(ip);
    }
  }

  localStorage.removeItem(`${MEDIA_RESTORE_PREFIX}${ip}`);
}

async function exclusive(ip: string, task: () => Promise<void>): Promise<void> {
  if (busy.has(ip)) return;
  busy.add(ip);
  try {
    await task();
  } finally {
    busy.delete(ip);
  }
}

async function pollOnce(): Promise<MediaSessionInfo | null> {
  try {
    const raw = await getMediaSession(lastCoverHash);
    const merged = mergeSession(raw);
    session.value = merged;
    return merged;
  } catch (error) {
    console.warn('[Media] Failed to read media session:', error);
    return null;
  }
}

async function tick(): Promise<void> {
  if (!shouldPollMedia()) return;
  const info = await pollOnce();
  if (!info || !info.supported) return;

  const ips = new Set([
    ...knownMediaIps(),
    ...activeSessions.keys(),
    ...pendingRestoreIps(),
  ]);

  const isPlaying = info.active && (info.status === 'playing' || info.status === 'changing');

  for (const ip of ips) {
    const settings = loadMediaSettings(ip);
    const current = activeSessions.get(ip);

    // Yield immediately if an active game or assistant occupies this screen.
    if (
      isScreenUsedByGame(ip, current?.screenIndex ?? settings.screenIndex) ||
      isScreenUsedByAssistant(ip, current?.screenIndex ?? settings.screenIndex)
    ) {
      continue;
    }

    if (current?.manual) {
      if (info.active) {
        const candidate = buildMediaScreen(info, settings.screenIndex, settings.showText);
        if (current.screenIndex !== settings.screenIndex || current.signature !== candidate.signature) {
          void exclusive(ip, () => sendMediaToDevice(ip, settings.screenIndex, info, settings.showText, true));
        }
      }
      continue;
    }

    if (!settings.enabled) {
      if (current || hasPendingMediaRestore(ip) !== null) {
        void exclusive(ip, () => restore(ip));
      }
      continue;
    }

    const shouldShow = settings.onlyWhilePlaying ? isPlaying : info.active;

    if (shouldShow) {
      clearHideTimer(ip);
      const candidate = buildMediaScreen(info, settings.screenIndex, settings.showText);
      const needsResend =
        !current ||
        current.screenIndex !== settings.screenIndex ||
        current.signature !== candidate.signature;
      if (needsResend) {
        void exclusive(ip, () => sendMediaToDevice(ip, settings.screenIndex, info, settings.showText, false));
      } else if (await deviceLostScreen(ip, current)) {
        console.warn(`[Media] ${ip} stopped fetching screen ${current.screenIndex}; sending again`);
        void exclusive(ip, () => sendMediaToDevice(ip, settings.screenIndex, info, settings.showText, false));
      }
    } else if (current) {
      if (settings.onlyWhilePlaying) {
        scheduleHide(ip);
      } else {
        void exclusive(ip, () => restore(ip));
      }
    } else if (hasPendingMediaRestore(ip) !== null) {
      void exclusive(ip, () => restore(ip));
    }
  }
}

export function startMediaWatcher(): void {
  if (timer !== undefined) return;
  void tick();
  timer = window.setInterval(() => void tick(), POLL_MS);
}

export function attachMediaView(): void {
  viewSubscribers++;
  void pollOnce();
}

export function detachMediaView(): void {
  viewSubscribers = Math.max(0, viewSubscribers - 1);
}

export async function showMediaScreen(ip: string): Promise<void> {
  clearHideTimer(ip);
  const settings = loadMediaSettings(ip);
  const live = session.value ?? (await pollOnce());
  const info = live?.active ? live : SAMPLE_MEDIA_SESSION;
  await exclusive(ip, () => sendMediaToDevice(ip, settings.screenIndex, info, settings.showText, true));
}

export async function restoreMediaScreen(ip: string): Promise<void> {
  await exclusive(ip, () => restore(ip));
}

export function forgetMediaDevice(ip: string): void {
  clearHideTimer(ip);
  if (!activeSessions.delete(ip)) return;
  updateShowing();
}

/** Re-sends the active Now Playing screen after a device comes back online. */
export async function reapplyMediaOnReconnect(ip: string): Promise<void> {
  const current = activeSessions.get(ip);
  if (!current) return;
  const settings = loadMediaSettings(ip);
  if (isScreenUsedByGame(ip, current.screenIndex) || isScreenUsedByAssistant(ip, current.screenIndex)) return;
  const info = session.value?.active ? session.value : current.manual ? SAMPLE_MEDIA_SESSION : null;
  if (!info) return;
  await exclusive(ip, () => sendMediaToDevice(ip, current.screenIndex, info, settings.showText, current.manual));
}

export function useMediaSession() {
  return { session, showing, mediaSettingsRevision };
}

if (import.meta.hot) {
  import.meta.hot.dispose((data) => {
    data.running = timer !== undefined;
    window.clearInterval(timer);
    for (const id of hideTimers.values()) window.clearTimeout(id);
    hideTimers.clear();
  });
  if (import.meta.hot.data.running) startMediaWatcher();
}
