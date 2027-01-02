import { ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';

import {
  clearAssistantSessions,
  getAssistantIntegrations,
  getAssistantStatus,
  installAssistantHooks,
  simulateAssistantEvent,
  syncAssistantSlots,
  uninstallAssistantHooks,
  type SimulateAssistantPayload,
} from '../api/assistant';
import {
  astrotooCreateWatchface,
  astrotooGetClockInfo,
  astrotooPatchWatchface,
} from '../api/astrotoo';
import { getActiveClockId, selectClock } from '../api/clockStore';
import { getLiveScreenIdle } from '../api/games';
import type {
  AgentState,
  AssistantDeviceProfile,
  AssistantDeviceSettings,
  AssistantIntegrationInfo,
  AssistantLayoutMode,
  AssistantSession,
  AssistantStatus,
} from '../types/assistant';
import type { ScreenConfigs } from '../types/screen';
import type { KnownDevice } from '../utils/knownDevices';
import { getAmbientLight } from '../utils/ambientLight';
import {
  buildAssistantScreen,
  buildAstroTooAssistantScreen,
  buildPixooAssistantScreen,
  getAssistantDeviceProfile,
} from '../utils/assistantScreens';
import { loadKnownDevices } from '../utils/knownDevices';
import { sendConfigsToDevice, sendScreen } from '../utils/screenRender';
import { gameLayout, loadGameSettings, useGames } from './useGames';
import {
  loadPcMonitorSettings,
  pausePcMonitorAndWait,
  reactivatePcMonitor,
  resumePcMonitor,
} from './usePcMonitorSend';
import { hasCustomContent, restoreDialsForScreens } from './useScreenProfiles';

/**
 * Orchestrates AI coding assistant sessions across ALL Divoom device families:
 * - Times Gate: 5 × 128×128 LCDs, sticky multi-screen allocation, live type-23
 *   placeholders, PC Monitor pause/resume, optional Ambient Light alert.
 * - AstroToo: 480×480 watchface (static background or animated `disp: 13` GIF),
 *   auto-reuses a single created watchface and restores the previous clock ID.
 * - Pixoo / Ditoo: native 64×64 / 32×32 / 16×16 static PNG or animated GIF,
 *   restoring the previous clock ID (or saved screen config) when idle.
 */

export const ASSISTANTS_SETTINGS_PREFIX = 'assistants_';
export const ASSISTANTS_RESTORE_PREFIX = 'assistants_restore_';
export const ASSISTANTS_ASTROTOO_CLOCK_PREFIX = 'assistants_astrotoo_clock_';

export const DEFAULT_ASSISTANT_SETTINGS: AssistantDeviceSettings = {
  enabled: false,
  screens: [1, 2, 3, 4],
  layoutMode: 'multi',
  animated: false,
  showMetrics: true,
  showDetails: true,
  timeoutSeconds: 600,
  ambientAlert: false,
};

const POLL_MS = 1000;
const IDLE_CHECK_MS = 10_000;
const LOST_AFTER_SECONDS = 30;
const SEND_PACE_MS = 300;
const RESTORE_PACE_MS = 250;
const BASE_RETRY_MS = 5000;
const MAX_RETRY_MS = 30_000;
const PAUSE_REASON = 'assistants';

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const STATE_PRIORITY: Record<AgentState, number> = {
  waiting: 6,
  error: 5,
  working: 4,
  thinking: 3,
  done: 2,
  idle: 1,
};

interface RestoreRecord {
  screens: number[];
  previousClockId?: number | null;
}

interface ActiveSlotEntry {
  sessionId: string;
  signature: string;
  checkedAt: number;
}

const status = ref<AssistantStatus>({
  listening: false,
  port: 47633,
  error: null,
  sessions: [],
});
const integrations = ref<AssistantIntegrationInfo[]>([]);
/** Device IP -> slot index -> session_id currently displayed on that device. */
const deviceAssignments = ref<Record<string, Record<number, string>>>({});
/** Bumped whenever device settings or mascot config changes so UI/controller re-syncs. */
export const assistantsRevision = ref(0);

const activeSlots = new Map<string, Map<number, ActiveSlotEntry>>();
const ambientAlertState = new Map<string, 'waiting' | 'error'>();
const retryAfter = new Map<string, { until: number; failures: number }>();
const busy = new Set<string>();
let timer: number | undefined;
let viewSubscribers = 0;
let lastSyncedSlotsKey = '';

function isBackingOff(ip: string): boolean {
  const entry = retryAfter.get(ip);
  return entry !== undefined && Date.now() < entry.until;
}

function recordSendSuccess(ip: string): void {
  retryAfter.delete(ip);
}

function recordSendFailure(ip: string): void {
  const prev = retryAfter.get(ip)?.failures ?? 0;
  const failures = Math.min(prev + 1, 6);
  const delay = Math.min(BASE_RETRY_MS * Math.pow(2, failures - 1), MAX_RETRY_MS);
  retryAfter.set(ip, { until: Date.now() + delay, failures });
}

function readJson<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

function findKnownDevice(ip: string): KnownDevice | null {
  return loadKnownDevices().find((d) => d.ip_address === ip) ?? null;
}

function readAstroTooAssistantClockId(ip: string): number | null {
  const raw = localStorage.getItem(`${ASSISTANTS_ASTROTOO_CLOCK_PREFIX}${ip}`);
  if (!raw) return null;
  const n = Number(raw);
  return Number.isFinite(n) && n > 0 ? n : null;
}

function writeAstroTooAssistantClockId(ip: string, clockId: number): void {
  localStorage.setItem(`${ASSISTANTS_ASTROTOO_CLOCK_PREFIX}${ip}`, String(clockId));
}

export function loadAssistantSettings(ip: string): AssistantDeviceSettings {
  const raw = readJson<Partial<AssistantDeviceSettings>>(`${ASSISTANTS_SETTINGS_PREFIX}${ip}`);
  const validScreens = Array.isArray(raw?.screens)
    ? [...new Set(raw.screens.filter((n): n is number => Number.isInteger(n) && n >= 0 && n <= 4))].sort(
        (a, b) => a - b,
      )
    : [...DEFAULT_ASSISTANT_SETTINGS.screens];
  const layoutMode: AssistantLayoutMode = raw?.layoutMode === 'single' ? 'single' : 'multi';
  const timeoutSeconds =
    typeof raw?.timeoutSeconds === 'number' && raw.timeoutSeconds >= 60 && raw.timeoutSeconds <= 7200
      ? Math.round(raw.timeoutSeconds)
      : DEFAULT_ASSISTANT_SETTINGS.timeoutSeconds;

  return {
    enabled: Boolean(raw?.enabled),
    screens: validScreens,
    layoutMode,
    animated: raw?.animated ?? DEFAULT_ASSISTANT_SETTINGS.animated,
    showMetrics: raw?.showMetrics ?? DEFAULT_ASSISTANT_SETTINGS.showMetrics,
    showDetails: raw?.showDetails ?? DEFAULT_ASSISTANT_SETTINGS.showDetails,
    timeoutSeconds,
    ambientAlert: raw?.ambientAlert ?? DEFAULT_ASSISTANT_SETTINGS.ambientAlert,
  };
}

export function saveAssistantSettings(ip: string, patch: Partial<AssistantDeviceSettings>): void {
  const next: AssistantDeviceSettings = { ...loadAssistantSettings(ip), ...patch };
  next.screens = [...new Set(next.screens.filter((n) => Number.isInteger(n) && n >= 0 && n <= 4))].sort(
    (a, b) => a - b,
  );
  localStorage.setItem(`${ASSISTANTS_SETTINGS_PREFIX}${ip}`, JSON.stringify(next));
  assistantsRevision.value++;
}

export function bumpMascotsRevision(): void {
  assistantsRevision.value++;
}

function knownAssistantIps(): string[] {
  const ips: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(ASSISTANTS_SETTINGS_PREFIX)) continue;
    if (
      key.startsWith(ASSISTANTS_RESTORE_PREFIX) ||
      key.startsWith(ASSISTANTS_ASTROTOO_CLOCK_PREFIX)
    ) {
      continue;
    }
    const ip = key.slice(ASSISTANTS_SETTINGS_PREFIX.length);
    if (ip) ips.push(ip);
  }
  return ips;
}

function pendingRestoreIps(): string[] {
  const ips: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key?.startsWith(ASSISTANTS_RESTORE_PREFIX)) continue;
    const ip = key.slice(ASSISTANTS_RESTORE_PREFIX.length);
    if (ip) ips.push(ip);
  }
  return ips;
}

function readPendingRestore(ip: string): RestoreRecord | null {
  const rec = readJson<RestoreRecord>(`${ASSISTANTS_RESTORE_PREFIX}${ip}`);
  if (!rec || !Array.isArray(rec.screens)) return null;
  return {
    screens: [...new Set(rec.screens.filter((n) => Number.isInteger(n) && n >= 0 && n <= 4))],
    previousClockId:
      typeof rec.previousClockId === 'number' && rec.previousClockId > 0
        ? rec.previousClockId
        : null,
  };
}

function writePendingRestore(ip: string, record: RestoreRecord | null): void {
  if (!record || (record.screens.length === 0 && !record.previousClockId)) {
    localStorage.removeItem(`${ASSISTANTS_RESTORE_PREFIX}${ip}`);
  } else {
    localStorage.setItem(
      `${ASSISTANTS_RESTORE_PREFIX}${ip}`,
      JSON.stringify({
        screens: [...new Set(record.screens)].sort((a, b) => a - b),
        previousClockId: record.previousClockId ?? null,
      } satisfies RestoreRecord),
    );
  }
}

function shouldPoll(): boolean {
  if (viewSubscribers > 0) return true;
  if (activeSlots.size > 0 || pendingRestoreIps().length > 0) return true;
  return knownAssistantIps().some((ip) => loadAssistantSettings(ip).enabled);
}

function isScreenUsedByGame(ip: string, screenIndex: number): boolean {
  const activeGame = useGames().showing.value[ip];
  if (!activeGame) return false;
  const layout = gameLayout(activeGame, loadGameSettings(ip, activeGame));
  return layout[screenIndex] !== null && layout[screenIndex] !== undefined;
}

/** Used by `useMediaSession.ts` and `useDeviceMoves.ts` so they yield to active assistant slots. */
export function isScreenUsedByAssistant(ip: string, screenIndex: number): boolean {
  return activeSlots.get(ip)?.has(screenIndex) ?? false;
}

/** Pending Times Gate slots remembered in `assistants_restore_<ip>`. */
export function hasPendingAssistantRestore(ip: string): number[] {
  return readPendingRestore(ip)?.screens ?? [];
}

export function forgetAssistantDevice(ip: string): void {
  activeSlots.delete(ip);
  ambientAlertState.delete(ip);
  retryAfter.delete(ip);
  updateReactiveAssignments();
}

function updateReactiveAssignments(): void {
  const next: Record<string, Record<number, string>> = {};
  for (const [ip, slots] of activeSlots.entries()) {
    if (slots.size === 0) continue;
    const map: Record<number, string> = {};
    for (const [slotIdx, entry] of slots.entries()) {
      map[slotIdx] = entry.sessionId;
    }
    next[ip] = map;
  }
  deviceAssignments.value = next;
}

function syncSlotsToRust(primaryAssignment: Map<number, AssistantSession>): void {
  const arr: (string | null)[] = [null, null, null, null, null];
  for (const [slot, session] of primaryAssignment.entries()) {
    if (slot >= 0 && slot < 5) arr[slot] = session.session_id;
  }
  const key = JSON.stringify(arr);
  if (key === lastSyncedSlotsKey) return;
  lastSyncedSlotsKey = key;
  void syncAssistantSlots(arr).catch(() => {
    // Non-fatal in mock/shutdown states.
  });
}

function sortByPriority(sessions: AssistantSession[]): AssistantSession[] {
  return [...sessions].sort((a, b) => {
    const dp = STATE_PRIORITY[b.state] - STATE_PRIORITY[a.state];
    if (dp !== 0) return dp;
    return b.updated_at_ms - a.updated_at_ms;
  });
}

function allocateSessions(
  sessions: AssistantSession[],
  availableSlots: number[],
  mode: AssistantLayoutMode,
  previous: Map<number, ActiveSlotEntry>,
): Map<number, AssistantSession> {
  const out = new Map<number, AssistantSession>();
  if (sessions.length === 0 || availableSlots.length === 0) return out;

  const sorted = sortByPriority(sessions);
  if (mode === 'single') {
    out.set(availableSlots[0], sorted[0]);
    return out;
  }

  const chosen = sorted.slice(0, availableSlots.length);
  const chosenIds = new Set(chosen.map((s) => s.session_id));
  const usedSlots = new Set<number>();
  const placedIds = new Set<string>();

  for (const slot of availableSlots) {
    const prevEntry = previous.get(slot);
    if (!prevEntry || !chosenIds.has(prevEntry.sessionId)) continue;
    const match = chosen.find((s) => s.session_id === prevEntry.sessionId);
    if (match) {
      out.set(slot, match);
      usedSlots.add(slot);
      placedIds.add(match.session_id);
    }
  }

  const freeSlots = availableSlots.filter((s) => !usedSlots.has(s));
  for (const session of chosen) {
    if (placedIds.has(session.session_id)) continue;
    const slot = freeSlots.shift();
    if (slot === undefined) break;
    out.set(slot, session);
  }

  return out;
}

function readScreenConfigs(ip: string): ScreenConfigs {
  return readJson<ScreenConfigs>(`screen_configs_${encodeURIComponent(ip)}`) ?? {};
}

// ---------------------------------------------------------------------------
// Restore handlers per device family
// ---------------------------------------------------------------------------

async function restoreTimesGateSlots(
  ip: string,
  slotsToRestore: number[],
  keepActiveDials: boolean,
): Promise<number[]> {
  const unique = [...new Set(slotsToRestore)].filter((s) => !isScreenUsedByGame(ip, s));
  if (unique.length === 0) {
    if (!keepActiveDials) await resumePcMonitor(ip, PAUSE_REASON);
    return [];
  }

  const configs = readScreenConfigs(ip);
  const pcMonitor = loadPcMonitorSettings(ip);
  const dialSlots: number[] = [];
  const deferredDialSlots: number[] = [];
  let pcMonitorFreed = false;
  let sentAny = false;

  for (const slot of unique) {
    if (pcMonitor?.enabled && pcMonitor.lcdIndex === slot) {
      pcMonitorFreed = true;
    } else if (hasCustomContent(configs[slot])) {
      if (sentAny) await sleep(RESTORE_PACE_MS);
      try {
        await sendScreen(ip, { ...configs[slot], screenIndex: slot });
        sentAny = true;
      } catch (err) {
        console.error(`[Assistants] Failed to restore custom screen ${slot} on ${ip}:`, err);
      }
    } else if (keepActiveDials) {
      // Never toggle dials mid-session: Times Gate redraws all 5 screens and wipes active mascots.
      deferredDialSlots.push(slot);
    } else {
      dialSlots.push(slot);
    }
  }

  if (dialSlots.length > 0) {
    if (sentAny) await sleep(RESTORE_PACE_MS);
    await restoreDialsForScreens(ip, dialSlots);
    const dialSet = new Set(dialSlots);
    const stillActive = activeSlots.get(ip);
    for (let i = 0; i < 5; i++) {
      if (dialSet.has(i) || stillActive?.has(i) || isScreenUsedByGame(ip, i)) continue;
      if (!hasCustomContent(configs[i])) continue;
      await sleep(RESTORE_PACE_MS);
      try {
        await sendScreen(ip, { ...configs[i], screenIndex: i });
      } catch (err) {
        console.error(`[Assistants] Failed to re-send custom screen ${i} on ${ip}:`, err);
      }
    }
    if (pcMonitorFreed) {
      // Resume once: never call both reactivatePcMonitor and resumePcMonitor.
      await resumePcMonitor(ip, PAUSE_REASON);
    } else if (pcMonitor?.enabled && !stillActive?.has(pcMonitor.lcdIndex)) {
      await reactivatePcMonitor(ip);
    }
  } else if (pcMonitorFreed || (!keepActiveDials && !activeSlots.get(ip)?.has(pcMonitor?.lcdIndex ?? -1))) {
    await resumePcMonitor(ip, PAUSE_REASON);
  }

  return deferredDialSlots;
}

async function restoreSingleScreenDevice(
  ip: string,
  device: KnownDevice | null,
  profile: AssistantDeviceProfile,
  restore: RestoreRecord | null,
): Promise<void> {
  const prevClockId = restore?.previousClockId ?? null;
  if (prevClockId && prevClockId > 0) {
    try {
      await selectClock({
        ipAddress: ip,
        deviceId: device?.device_id ?? null,
        deviceType: device?.device_type ?? null,
        clockId: prevClockId,
      });
      if (profile.family === 'pixoo') {
        await invoke('clear_device_screens', { ipAddress: ip, screens: [0] });
      }
      return;
    } catch (err) {
      console.warn(`[Assistants] Failed to restore clock #${prevClockId} on ${ip}:`, err);
    }
  }
  if (profile.family === 'pixoo') {
    const configs = readScreenConfigs(ip);
    if (hasCustomContent(configs[0])) {
      await sendConfigsToDevice(ip, configs, device?.device_type);
    }
  }
}

async function applyAmbientAlert(
  ip: string,
  settings: AssistantDeviceSettings,
  sessions: AssistantSession[],
): Promise<void> {
  const prev = ambientAlertState.get(ip);
  const next: 'waiting' | 'error' | null =
    settings.enabled && settings.ambientAlert
      ? sessions.some((s) => s.state === 'waiting')
        ? 'waiting'
        : sessions.some((s) => s.state === 'error')
          ? 'error'
          : null
      : null;

  if (next === (prev ?? null)) return;

  try {
    if (next) {
      await invoke('set_ambient_light', {
        ipAddress: ip,
        light: {
          on: true,
          brightness: 95,
          effect: 9,
          color: next === 'waiting' ? '#F59E0B' : '#EF4444',
        },
      });
      ambientAlertState.set(ip, next);
    } else if (prev) {
      const saved = getAmbientLight(ip);
      if (saved) {
        await invoke('set_ambient_light', { ipAddress: ip, light: saved });
      }
      ambientAlertState.delete(ip);
    }
  } catch (err) {
    console.warn(`[Assistants] Ambient light alert failed on ${ip}:`, err);
  }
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

async function deviceLostSlot(ip: string, entry: ActiveSlotEntry, slot: number): Promise<boolean> {
  if (Date.now() - entry.checkedAt < IDLE_CHECK_MS) return false;
  entry.checkedAt = Date.now();
  try {
    const idle = await getLiveScreenIdle(ip);
    const seconds = idle[slot];
    return seconds !== null && seconds > LOST_AFTER_SECONDS;
  } catch {
    return false;
  }
}

// ---------------------------------------------------------------------------
// Per-family device sync
// ---------------------------------------------------------------------------

async function syncPixooDevice(
  ip: string,
  device: KnownDevice | null,
  profile: AssistantDeviceProfile,
  settings: AssistantDeviceSettings,
  sessions: AssistantSession[],
): Promise<Map<number, AssistantSession>> {
  const previous = activeSlots.get(ip) ?? new Map<number, ActiveSlotEntry>();
  const pendingRestore = readPendingRestore(ip);

  if (!settings.enabled || sessions.length === 0) {
    const hadActive = previous.size > 0 || pendingRestore !== null;
    activeSlots.delete(ip);
    updateReactiveAssignments();
    if (hadActive) {
      await restoreSingleScreenDevice(ip, device, profile, pendingRestore);
      writePendingRestore(ip, null);
    }
    return new Map();
  }

  const primary = sortByPriority(sessions)[0];
  const badge = sessions.length > 1 ? `1/${sessions.length}` : null;
  const payload = buildPixooAssistantScreen(profile.canvasSize, primary, settings, badge);
  const prevEntry = previous.get(0);

  if (!prevEntry) {
    const prevClockId =
      pendingRestore?.previousClockId ?? (await getActiveClockId(ip).catch(() => null));
    writePendingRestore(ip, { screens: [0], previousClockId: prevClockId });
  }

  if (!prevEntry || prevEntry.signature !== payload.signature) {
    try {
      const gif = settings.animated && payload.renderGif ? await payload.renderGif() : null;
      if (gif) {
        await invoke('upload_pixoo_animated_image', {
          ipAddress: ip,
          canvasSize: profile.canvasSize,
          data: gif,
          overlay: null,
        });
      } else {
        const png = await payload.renderPng();
        await invoke('upload_pixoo_image_data', {
          ipAddress: ip,
          canvasSize: profile.canvasSize,
          data: png,
        });
      }
      activeSlots.set(
        ip,
        new Map([[0, { sessionId: primary.session_id, signature: payload.signature, checkedAt: Date.now() }]]),
      );
      recordSendSuccess(ip);
      updateReactiveAssignments();
    } catch (err) {
      recordSendFailure(ip);
      console.error(`[Assistants] Failed to send Pixoo screen to ${ip}:`, err);
    }
  }

  return new Map([[0, primary]]);
}

async function syncAstroTooDevice(
  ip: string,
  device: KnownDevice | null,
  profile: AssistantDeviceProfile,
  settings: AssistantDeviceSettings,
  sessions: AssistantSession[],
): Promise<Map<number, AssistantSession>> {
  const previous = activeSlots.get(ip) ?? new Map<number, ActiveSlotEntry>();
  const pendingRestore = readPendingRestore(ip);

  if (!settings.enabled || sessions.length === 0) {
    const hadActive = previous.size > 0 || pendingRestore !== null;
    activeSlots.delete(ip);
    updateReactiveAssignments();
    if (hadActive) {
      await restoreSingleScreenDevice(ip, device, profile, pendingRestore);
      writePendingRestore(ip, null);
    }
    return new Map();
  }

  const primary = sortByPriority(sessions)[0];
  const badge = sessions.length > 1 ? `1/${sessions.length}` : null;
  const payload = buildAstroTooAssistantScreen(primary, settings, badge);
  const prevEntry = previous.get(0);
  const deviceId = device?.device_id ?? null;

  if (!prevEntry) {
    let prevClockId = pendingRestore?.previousClockId ?? null;
    if (!prevClockId) {
      const savedAssistantId = readAstroTooAssistantClockId(ip);
      const info = await astrotooGetClockInfo(ip, deviceId).catch(() => null);
      if (info?.clock_id && info.clock_id !== savedAssistantId) {
        prevClockId = info.clock_id;
      }
    }
    writePendingRestore(ip, { screens: [0], previousClockId: prevClockId });
  }

  if (!prevEntry || prevEntry.signature !== payload.signature) {
    try {
      const rendered = await payload.render();
      const existingId = readAstroTooAssistantClockId(ip);
      let usedId: number;
      if (existingId) {
        try {
          await astrotooPatchWatchface(
            ip,
            deviceId,
            existingId,
            'PixelHub Assistant',
            rendered.backgroundData,
            rendered.items,
            rendered.backgroundColor,
            rendered.itemAssets,
          );
          usedId = existingId;
        } catch {
          usedId = await astrotooCreateWatchface(
            ip,
            deviceId,
            'PixelHub Assistant',
            rendered.backgroundData,
            rendered.items,
            rendered.backgroundColor,
            rendered.itemAssets,
          );
          writeAstroTooAssistantClockId(ip, usedId);
        }
      } else {
        usedId = await astrotooCreateWatchface(
          ip,
          deviceId,
          'PixelHub Assistant',
          rendered.backgroundData,
          rendered.items,
          rendered.backgroundColor,
          rendered.itemAssets,
        );
        writeAstroTooAssistantClockId(ip, usedId);
      }

      activeSlots.set(
        ip,
        new Map([[0, { sessionId: primary.session_id, signature: payload.signature, checkedAt: Date.now() }]]),
      );
      recordSendSuccess(ip);
      updateReactiveAssignments();
    } catch (err) {
      recordSendFailure(ip);
      console.error(`[Assistants] Failed to send AstroToo screen to ${ip}:`, err);
    }
  }

  return new Map([[0, primary]]);
}

async function syncTimesGateDevice(
  ip: string,
  settings: AssistantDeviceSettings,
  sessions: AssistantSession[],
): Promise<Map<number, AssistantSession>> {
  const previous = activeSlots.get(ip) ?? new Map<number, ActiveSlotEntry>();
  const pendingRestore = readPendingRestore(ip)?.screens ?? [];

  if (!settings.enabled || settings.screens.length === 0 || sessions.length === 0) {
    const toRestore = [...new Set([...previous.keys(), ...pendingRestore])];
    activeSlots.delete(ip);
    updateReactiveAssignments();
    if (toRestore.length > 0) {
      await sleep(350);
      await restoreTimesGateSlots(ip, toRestore, false);
      writePendingRestore(ip, null);
    }
    await applyAmbientAlert(ip, settings, []);
    return new Map();
  }

  const available = settings.screens.filter((s) => !isScreenUsedByGame(ip, s));
  const target = allocateSessions(sessions, available, settings.layoutMode, previous);
  const overflowTotal = sessions.length;

  // Sync slot -> session_id to Rust BEFORE sending so the device's first poll gets live values.
  syncSlotsToRust(target);

  const pcMonitor = loadPcMonitorSettings(ip);
  if (pcMonitor?.enabled && target.has(pcMonitor.lcdIndex)) {
    await pausePcMonitorAndWait(ip, PAUSE_REASON);
  }

  const nextMap = new Map<number, ActiveSlotEntry>();
  const freedSlots: number[] = [];

  for (const prevSlot of previous.keys()) {
    if (!target.has(prevSlot)) freedSlots.push(prevSlot);
  }
  for (const s of pendingRestore) {
    if (!previous.has(s) && !target.has(s)) freedSlots.push(s);
  }

  const showOverflow = overflowTotal > available.length;
  let overflowIdx = 0;
  let sentCount = 0;

  for (const [slot, session] of target.entries()) {
    overflowIdx++;
    const badge = showOverflow && overflowIdx === 1 ? `1/${overflowTotal}` : null;
    const screen = buildAssistantScreen(slot, session, settings, badge);
    const prevEntry = previous.get(slot);

    const needsSend =
      !prevEntry ||
      prevEntry.signature !== screen.signature ||
      (await deviceLostSlot(ip, prevEntry, slot));

    if (needsSend) {
      if (sentCount > 0) await sleep(SEND_PACE_MS);
      try {
        await sendScreen(ip, screen.config, screen.paint, screen.animatedBackground);
        sentCount++;
        recordSendSuccess(ip);
        nextMap.set(slot, {
          sessionId: session.session_id,
          signature: screen.signature,
          checkedAt: Date.now(),
        });
      } catch (err) {
        recordSendFailure(ip);
        console.error(`[Assistants] Failed to send slot ${slot} to ${ip}:`, err);
        if (prevEntry) nextMap.set(slot, prevEntry);
      }
    } else {
      nextMap.set(slot, prevEntry);
    }
  }

  if (nextMap.size > 0) activeSlots.set(ip, nextMap);
  else activeSlots.delete(ip);
  updateReactiveAssignments();

  const deferredDials =
    freedSlots.length > 0
      ? await restoreTimesGateSlots(ip, freedSlots, nextMap.size > 0)
      : [];

  // Only remember slots that actually succeeded (+ any deferred dial slots awaiting session end).
  const allTouched = [...new Set([...nextMap.keys(), ...deferredDials])];
  writePendingRestore(ip, allTouched.length > 0 ? { screens: allTouched } : null);

  await applyAmbientAlert(ip, settings, sessions);
  return target;
}

async function syncDevice(ip: string, sessions: AssistantSession[]): Promise<Map<number, AssistantSession>> {
  const settings = loadAssistantSettings(ip);
  const device = findKnownDevice(ip);
  const profile = getAssistantDeviceProfile(device?.device_type);

  if (profile.family === 'astrotoo') {
    return syncAstroTooDevice(ip, device, profile, settings, sessions);
  }
  if (profile.family === 'pixoo') {
    return syncPixooDevice(ip, device, profile, settings, sessions);
  }
  return syncTimesGateDevice(ip, settings, sessions);
}

async function pollOnce(): Promise<void> {
  const ips = [
    ...new Set([
      ...knownAssistantIps(),
      ...activeSlots.keys(),
      ...pendingRestoreIps(),
    ]),
  ];
  const maxTimeout = ips.reduce(
    (max, ip) => Math.max(max, loadAssistantSettings(ip).timeoutSeconds),
    DEFAULT_ASSISTANT_SETTINGS.timeoutSeconds,
  );

  let nextStatus: AssistantStatus;
  try {
    nextStatus = await getAssistantStatus(maxTimeout);
    status.value = nextStatus;
  } catch (err) {
    console.warn('[Assistants] Failed to poll status:', err);
    return;
  }

  let primaryAssignment = new Map<number, AssistantSession>();
  for (const ip of ips) {
    if (busy.has(ip) || isBackingOff(ip)) continue;
    void exclusive(ip, async () => {
      const assigned = await syncDevice(ip, nextStatus.sessions);
      if (assigned.size > 0 && primaryAssignment.size === 0) {
        primaryAssignment = assigned;
        syncSlotsToRust(assigned);
      }
    });
  }
  if (ips.length === 0) {
    syncSlotsToRust(new Map());
  }
}

/** Re-sends active assistant screens after a device comes back online (e.g. reboot). */
export async function reapplyAssistantsOnReconnect(ip: string): Promise<void> {
  const settings = loadAssistantSettings(ip);
  if (!settings.enabled || status.value.sessions.length === 0) return;
  retryAfter.delete(ip);
  // Clear cached entries so syncDevice sends them again cleanly.
  activeSlots.delete(ip);
  await exclusive(ip, async () => {
    await syncDevice(ip, status.value.sessions);
  });
}

async function tick(): Promise<void> {
  if (!shouldPoll()) return;
  await pollOnce();
}

export async function refreshAssistantIntegrations(): Promise<void> {
  try {
    integrations.value = await getAssistantIntegrations();
  } catch (err) {
    console.warn('[Assistants] Failed to load integrations:', err);
  }
}

export async function installHooksForAgent(
  agent: string,
  includeStatusline = false,
): Promise<AssistantIntegrationInfo> {
  const info = await installAssistantHooks(agent, includeStatusline);
  await refreshAssistantIntegrations();
  return info;
}

export async function uninstallHooksForAgent(agent: string): Promise<AssistantIntegrationInfo> {
  const info = await uninstallAssistantHooks(agent);
  await refreshAssistantIntegrations();
  return info;
}

export async function simulateSessionEvent(payload: SimulateAssistantPayload): Promise<void> {
  await simulateAssistantEvent(payload);
  await pollOnce();
}

export async function clearAllAssistantSessions(): Promise<void> {
  await clearAssistantSessions();
  await pollOnce();
}

export function startAssistantsWatcher(): void {
  if (timer !== undefined) return;
  void tick();
  timer = window.setInterval(() => void tick(), POLL_MS);
}

export function attachAssistantsView(): void {
  viewSubscribers++;
  void pollOnce();
  void refreshAssistantIntegrations();
}

export function detachAssistantsView(): void {
  viewSubscribers = Math.max(0, viewSubscribers - 1);
}

export function useAssistants() {
  return {
    status,
    integrations,
    deviceAssignments,
    assistantsRevision,
  };
}

if (import.meta.hot) {
  import.meta.hot.dispose((data) => {
    data.running = timer !== undefined;
    window.clearInterval(timer);
  });
  if (import.meta.hot.data.running) startAssistantsWatcher();
}
