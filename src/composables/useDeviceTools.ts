import { reactive } from 'vue';
import { ElMessage } from 'element-plus';

import {
  exitDeviceToolMode,
  setDeviceNoiseStatus,
  setDeviceStopwatch,
  setDeviceTimer,
} from '../api/tools';
import i18n from '../i18n';
import { sendSavedScreens } from './useDeviceMoves';
import { reportWriteFailure } from './useDeviceStatus';

export type ActiveTool = 'none' | 'timer' | 'pomodoro' | 'stopwatch' | 'noise';
export type TimerRunStatus = 'idle' | 'running' | 'paused' | 'finished';
export type PomodoroPhase = 'work' | 'short_break' | 'long_break';
export type PomodoroRunStatus = 'idle' | 'running' | 'paused';
export type StopwatchRunStatus = 'idle' | 'running' | 'paused';

export interface PomodoroConfig {
  workMinutes: number;
  shortBreakMinutes: number;
  longBreakMinutes: number;
  cyclesBeforeLongBreak: number;
  autoStartNext: boolean;
}

export interface PersistedToolsPrefs {
  timerMinutes: number;
  timerSeconds: number;
  pomodoro: PomodoroConfig;
}

export interface DeviceToolsState {
  activeTool: ActiveTool;
  exiting: boolean;
  timerMinutes: number;
  timerSeconds: number;
  timer: {
    status: TimerRunStatus;
    remainingSec: number;
    endAt: number | null;
  };
  pomodoroConfig: PomodoroConfig;
  pomodoro: {
    status: PomodoroRunStatus;
    phase: PomodoroPhase;
    completedWork: number;
    remainingSec: number;
    totalSec: number;
    endAt: number | null;
  };
  stopwatch: {
    status: StopwatchRunStatus;
    elapsedMs: number;
    accumulatedMs: number;
    startedAt: number | null;
  };
  noiseEnabled: boolean;
}

const STORAGE_PREFIX = 'tools_';
const TICK_INTERVAL_MS = 250;
const RESTORE_SCREENS_DELAY_MS = 2500;

const DEFAULT_POMODORO: PomodoroConfig = {
  workMinutes: 25,
  shortBreakMinutes: 5,
  longBreakMinutes: 15,
  cyclesBeforeLongBreak: 4,
  autoStartNext: true,
};

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const n = typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : fallback;
  return Math.max(min, Math.min(max, n));
}

function loadPrefs(ip: string): PersistedToolsPrefs {
  const defaults: PersistedToolsPrefs = {
    timerMinutes: 5,
    timerSeconds: 0,
    pomodoro: { ...DEFAULT_POMODORO },
  };
  try {
    const raw = localStorage.getItem(STORAGE_PREFIX + ip);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<PersistedToolsPrefs> | null;
    if (!parsed || typeof parsed !== 'object') return defaults;
    const p = parsed.pomodoro;
    return {
      timerMinutes: clampInt(parsed.timerMinutes, 0, 99, defaults.timerMinutes),
      timerSeconds: clampInt(parsed.timerSeconds, 0, 59, defaults.timerSeconds),
      pomodoro: {
        workMinutes: clampInt(p?.workMinutes, 1, 90, DEFAULT_POMODORO.workMinutes),
        shortBreakMinutes: clampInt(p?.shortBreakMinutes, 1, 60, DEFAULT_POMODORO.shortBreakMinutes),
        longBreakMinutes: clampInt(p?.longBreakMinutes, 1, 60, DEFAULT_POMODORO.longBreakMinutes),
        cyclesBeforeLongBreak: clampInt(p?.cyclesBeforeLongBreak, 2, 10, DEFAULT_POMODORO.cyclesBeforeLongBreak),
        autoStartNext: typeof p?.autoStartNext === 'boolean' ? p.autoStartNext : DEFAULT_POMODORO.autoStartNext,
      },
    };
  } catch {
    return defaults;
  }
}

function savePrefs(ip: string, state: DeviceToolsState): void {
  const prefs: PersistedToolsPrefs = {
    timerMinutes: state.timerMinutes,
    timerSeconds: state.timerSeconds,
    pomodoro: { ...state.pomodoroConfig },
  };
  localStorage.setItem(STORAGE_PREFIX + ip, JSON.stringify(prefs));
}

const states = new Map<string, DeviceToolsState>();
const restoreTimers = new Map<string, ReturnType<typeof setTimeout>>();

let ticker: ReturnType<typeof setInterval> | undefined;

function phaseDurationSec(config: PomodoroConfig, phase: PomodoroPhase): number {
  switch (phase) {
    case 'work':
      return config.workMinutes * 60;
    case 'short_break':
      return config.shortBreakMinutes * 60;
    case 'long_break':
      return config.longBreakMinutes * 60;
  }
}

export function getDeviceToolsState(ip: string): DeviceToolsState {
  let state = states.get(ip);
  if (!state) {
    const prefs = loadPrefs(ip);
    const timerTotal = prefs.timerMinutes * 60 + prefs.timerSeconds;
    const pomoTotal = phaseDurationSec(prefs.pomodoro, 'work');
    state = reactive<DeviceToolsState>({
      activeTool: 'none',
      exiting: false,
      timerMinutes: prefs.timerMinutes,
      timerSeconds: prefs.timerSeconds,
      timer: {
        status: 'idle',
        remainingSec: timerTotal,
        endAt: null,
      },
      pomodoroConfig: { ...prefs.pomodoro },
      pomodoro: {
        status: 'idle',
        phase: 'work',
        completedWork: 0,
        remainingSec: pomoTotal,
        totalSec: pomoTotal,
        endAt: null,
      },
      stopwatch: {
        status: 'idle',
        elapsedMs: 0,
        accumulatedMs: 0,
        startedAt: null,
      },
      noiseEnabled: false,
    });
    states.set(ip, state);
  }
  return state;
}

function playChime(): void {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const freqs = [587.33, 880];
    freqs.forEach((freq, i) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(freq, now + i * 0.16);
      gain.gain.setValueAtTime(0.0001, now + i * 0.16);
      gain.gain.exponentialRampToValueAtTime(0.12, now + i * 0.16 + 0.03);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + i * 0.16 + 0.35);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + i * 0.16);
      osc.stop(now + i * 0.16 + 0.38);
    });
    window.setTimeout(() => void ctx.close().catch(() => {}), 900);
  } catch {
    // Web Audio may be unavailable or blocked.
  }
}

function cancelRestore(ip: string): void {
  const existing = restoreTimers.get(ip);
  if (existing !== undefined) {
    clearTimeout(existing);
    restoreTimers.delete(ip);
  }
}

function scheduleRestoreSavedScreens(ip: string): void {
  cancelRestore(ip);
  const timer = setTimeout(() => {
    restoreTimers.delete(ip);
    void sendSavedScreens(ip);
  }, RESTORE_SCREENS_DELAY_MS);
  restoreTimers.set(ip, timer);
}

function stopOtherTicks(state: DeviceToolsState, keep: ActiveTool): void {
  if (keep !== 'timer' && state.timer.status === 'running') {
    state.timer.status = 'paused';
    state.timer.endAt = null;
  }
  if (keep !== 'pomodoro' && state.pomodoro.status === 'running') {
    state.pomodoro.status = 'paused';
    state.pomodoro.endAt = null;
  }
  if (keep !== 'stopwatch' && state.stopwatch.status === 'running') {
    if (state.stopwatch.startedAt !== null) {
      state.stopwatch.accumulatedMs += Date.now() - state.stopwatch.startedAt;
      state.stopwatch.elapsedMs = state.stopwatch.accumulatedMs;
    }
    state.stopwatch.startedAt = null;
    state.stopwatch.status = 'paused';
  }
  if (keep !== 'noise') {
    state.noiseEnabled = false;
  }
}

function hasAnyRunning(): boolean {
  for (const s of states.values()) {
    if (s.timer.status === 'running' || s.pomodoro.status === 'running' || s.stopwatch.status === 'running') {
      return true;
    }
  }
  return false;
}

function ensureTicker(): void {
  if (hasAnyRunning() && ticker === undefined) {
    ticker = setInterval(tickAll, TICK_INTERVAL_MS);
  } else if (!hasAnyRunning() && ticker !== undefined) {
    clearInterval(ticker);
    ticker = undefined;
  }
}

function tickAll(): void {
  const now = Date.now();
  for (const [ip, state] of states.entries()) {
    if (state.timer.status === 'running' && state.timer.endAt !== null) {
      const rem = Math.max(0, Math.ceil((state.timer.endAt - now) / 1000));
      state.timer.remainingSec = rem;
      if (rem === 0) {
        state.timer.status = 'finished';
        state.timer.endAt = null;
        playChime();
        ElMessage.info(i18n.global.t('tools.timerFinished'));
      }
    }

    if (state.pomodoro.status === 'running' && state.pomodoro.endAt !== null) {
      const rem = Math.max(0, Math.ceil((state.pomodoro.endAt - now) / 1000));
      state.pomodoro.remainingSec = rem;
      if (rem === 0) {
        void handlePomodoroPhaseComplete(ip, state);
      }
    }

    if (state.stopwatch.status === 'running' && state.stopwatch.startedAt !== null) {
      state.stopwatch.elapsedMs = state.stopwatch.accumulatedMs + (now - state.stopwatch.startedAt);
    }
  }
  ensureTicker();
}

function nextPomodoroPhase(state: DeviceToolsState): { phase: PomodoroPhase; completedWork: number } {
  if (state.pomodoro.phase === 'work') {
    const completed = state.pomodoro.completedWork + 1;
    const isLong = completed % state.pomodoroConfig.cyclesBeforeLongBreak === 0;
    return { phase: isLong ? 'long_break' : 'short_break', completedWork: completed };
  }
  return { phase: 'work', completedWork: state.pomodoro.completedWork };
}

async function handlePomodoroPhaseComplete(ip: string, state: DeviceToolsState): Promise<void> {
  const finishedPhase = state.pomodoro.phase;
  const { phase, completedWork } = nextPomodoroPhase(state);
  const totalSec = phaseDurationSec(state.pomodoroConfig, phase);

  state.pomodoro.phase = phase;
  state.pomodoro.completedWork = completedWork;
  state.pomodoro.totalSec = totalSec;
  state.pomodoro.remainingSec = totalSec;
  state.pomodoro.endAt = null;
  state.pomodoro.status = 'idle';

  playChime();
  const key =
    finishedPhase === 'work'
      ? phase === 'long_break'
        ? 'tools.pomodoroLongBreakReady'
        : 'tools.pomodoroBreakReady'
      : 'tools.pomodoroWorkReady';
  ElMessage.info(i18n.global.t(key));

  if (state.pomodoroConfig.autoStartNext) {
    await startPomodoro(ip);
  }
}

// ---------------------------------------------------------------------------
// Countdown timer
// ---------------------------------------------------------------------------

export function setTimerDuration(ip: string, minutes: number, seconds: number, maxMinutes = 99): void {
  const state = getDeviceToolsState(ip);
  state.timerMinutes = clampInt(minutes, 0, maxMinutes, state.timerMinutes);
  state.timerSeconds = clampInt(seconds, 0, 59, state.timerSeconds);
  if (state.timer.status === 'idle' || state.timer.status === 'finished') {
    state.timer.remainingSec = state.timerMinutes * 60 + state.timerSeconds;
    state.timer.status = 'idle';
  }
  savePrefs(ip, state);
}

export function applyTimerPreset(ip: string, minutes: number, maxMinutes = 99): void {
  const state = getDeviceToolsState(ip);
  state.timerMinutes = clampInt(minutes, 0, maxMinutes, state.timerMinutes);
  state.timerSeconds = 0;
  if (state.timer.status !== 'running') {
    state.timer.remainingSec = state.timerMinutes * 60 + state.timerSeconds;
    state.timer.status = 'idle';
  }
  savePrefs(ip, state);
}

export async function startTimer(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  const totalSec = state.timerMinutes * 60 + state.timerSeconds;
  if (totalSec <= 0) return;

  cancelRestore(ip);
  const minute = Math.floor(totalSec / 60);
  const second = totalSec % 60;
  try {
    await setDeviceTimer(ip, minute, second, true);
    stopOtherTicks(state, 'timer');
    state.activeTool = 'timer';
    state.timer.remainingSec = totalSec;
    state.timer.endAt = Date.now() + totalSec * 1000;
    state.timer.status = 'running';
    savePrefs(ip, state);
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function pauseTimer(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  if (state.timer.status !== 'running') return;
  const remaining =
    state.timer.endAt !== null ? Math.max(1, Math.ceil((state.timer.endAt - Date.now()) / 1000)) : state.timer.remainingSec;
  try {
    // On Times Gate, Status: 0 zeroes MM/SS on the device, so keep remainingSec locally for Resume.
    await setDeviceTimer(ip, 0, 0, false);
    state.timer.remainingSec = remaining;
    state.timer.endAt = null;
    state.timer.status = 'paused';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function resumeTimer(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  if (state.timer.status !== 'paused' || state.timer.remainingSec <= 0) return;
  cancelRestore(ip);
  const rem = state.timer.remainingSec;
  try {
    await setDeviceTimer(ip, Math.floor(rem / 60), rem % 60, true);
    stopOtherTicks(state, 'timer');
    state.activeTool = 'timer';
    state.timer.endAt = Date.now() + rem * 1000;
    state.timer.status = 'running';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function stopTimer(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  try {
    await setDeviceTimer(ip, 0, 0, false);
    state.timer.endAt = null;
    state.timer.status = 'idle';
    state.timer.remainingSec = state.timerMinutes * 60 + state.timerSeconds;
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

// ---------------------------------------------------------------------------
// Pomodoro (built on Tools/SetTimer)
// ---------------------------------------------------------------------------

export function updatePomodoroConfig(ip: string, patch: Partial<PomodoroConfig>): void {
  const state = getDeviceToolsState(ip);
  if (patch.workMinutes !== undefined) {
    state.pomodoroConfig.workMinutes = clampInt(patch.workMinutes, 1, 90, state.pomodoroConfig.workMinutes);
  }
  if (patch.shortBreakMinutes !== undefined) {
    state.pomodoroConfig.shortBreakMinutes = clampInt(patch.shortBreakMinutes, 1, 60, state.pomodoroConfig.shortBreakMinutes);
  }
  if (patch.longBreakMinutes !== undefined) {
    state.pomodoroConfig.longBreakMinutes = clampInt(patch.longBreakMinutes, 1, 60, state.pomodoroConfig.longBreakMinutes);
  }
  if (patch.cyclesBeforeLongBreak !== undefined) {
    state.pomodoroConfig.cyclesBeforeLongBreak = clampInt(
      patch.cyclesBeforeLongBreak,
      2,
      10,
      state.pomodoroConfig.cyclesBeforeLongBreak,
    );
  }
  if (patch.autoStartNext !== undefined) {
    state.pomodoroConfig.autoStartNext = patch.autoStartNext;
  }
  if (state.pomodoro.status === 'idle') {
    const total = phaseDurationSec(state.pomodoroConfig, state.pomodoro.phase);
    state.pomodoro.totalSec = total;
    state.pomodoro.remainingSec = total;
  }
  savePrefs(ip, state);
}

export async function startPomodoro(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  const rem =
    state.pomodoro.status === 'paused' && state.pomodoro.remainingSec > 0
      ? state.pomodoro.remainingSec
      : phaseDurationSec(state.pomodoroConfig, state.pomodoro.phase);
  if (rem <= 0) return;

  cancelRestore(ip);
  try {
    await setDeviceTimer(ip, Math.floor(rem / 60), rem % 60, true);
    stopOtherTicks(state, 'pomodoro');
    state.activeTool = 'pomodoro';
    if (state.pomodoro.status !== 'paused') {
      state.pomodoro.totalSec = rem;
    }
    state.pomodoro.remainingSec = rem;
    state.pomodoro.endAt = Date.now() + rem * 1000;
    state.pomodoro.status = 'running';
    savePrefs(ip, state);
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function pausePomodoro(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  if (state.pomodoro.status !== 'running') return;
  const remaining =
    state.pomodoro.endAt !== null
      ? Math.max(1, Math.ceil((state.pomodoro.endAt - Date.now()) / 1000))
      : state.pomodoro.remainingSec;
  try {
    await setDeviceTimer(ip, 0, 0, false);
    state.pomodoro.remainingSec = remaining;
    state.pomodoro.endAt = null;
    state.pomodoro.status = 'paused';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function resumePomodoro(ip: string): Promise<void> {
  await startPomodoro(ip);
}

export async function skipPomodoroPhase(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  const wasRunning = state.pomodoro.status === 'running';
  const { phase, completedWork } = nextPomodoroPhase(state);
  const totalSec = phaseDurationSec(state.pomodoroConfig, phase);

  state.pomodoro.phase = phase;
  state.pomodoro.completedWork = completedWork;
  state.pomodoro.totalSec = totalSec;
  state.pomodoro.remainingSec = totalSec;
  state.pomodoro.endAt = null;
  state.pomodoro.status = 'idle';

  if (wasRunning) {
    await startPomodoro(ip);
  } else {
    ensureTicker();
  }
}

export async function resetPomodoro(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  const wasOnDevice = state.activeTool === 'pomodoro' && state.pomodoro.status !== 'idle';
  if (wasOnDevice) {
    try {
      await setDeviceTimer(ip, 0, 0, false);
    } catch (error) {
      reportWriteFailure(ip, error);
      return;
    }
  }
  const total = phaseDurationSec(state.pomodoroConfig, 'work');
  state.pomodoro.phase = 'work';
  state.pomodoro.completedWork = 0;
  state.pomodoro.totalSec = total;
  state.pomodoro.remainingSec = total;
  state.pomodoro.endAt = null;
  state.pomodoro.status = 'idle';
  ensureTicker();
}

// ---------------------------------------------------------------------------
// Stopwatch
// ---------------------------------------------------------------------------

export async function startStopwatch(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  cancelRestore(ip);
  try {
    await setDeviceStopwatch(ip, 1);
    stopOtherTicks(state, 'stopwatch');
    state.activeTool = 'stopwatch';
    state.stopwatch.startedAt = Date.now();
    state.stopwatch.status = 'running';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function pauseStopwatch(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  try {
    await setDeviceStopwatch(ip, 0);
    if (state.stopwatch.status === 'running' && state.stopwatch.startedAt !== null) {
      state.stopwatch.accumulatedMs += Date.now() - state.stopwatch.startedAt;
      state.stopwatch.elapsedMs = state.stopwatch.accumulatedMs;
    }
    state.stopwatch.startedAt = null;
    state.stopwatch.status = 'paused';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function resetStopwatch(ip: string): Promise<void> {
  const state = getDeviceToolsState(ip);
  try {
    await setDeviceStopwatch(ip, 2);
    stopOtherTicks(state, 'stopwatch');
    state.activeTool = 'stopwatch';
    state.stopwatch.startedAt = null;
    state.stopwatch.accumulatedMs = 0;
    state.stopwatch.elapsedMs = 0;
    state.stopwatch.status = 'idle';
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

// ---------------------------------------------------------------------------
// Noise meter & exit tool mode
// ---------------------------------------------------------------------------

export async function setNoiseMeter(ip: string, enabled: boolean, isTimesGate: boolean): Promise<void> {
  const state = getDeviceToolsState(ip);
  cancelRestore(ip);
  try {
    await setDeviceNoiseStatus(ip, enabled);
    if (enabled) {
      stopOtherTicks(state, 'noise');
      state.noiseEnabled = true;
      state.activeTool = 'noise';
    } else {
      state.noiseEnabled = false;
      if (state.activeTool === 'noise') {
        state.activeTool = 'none';
      }
      if (isTimesGate) {
        scheduleRestoreSavedScreens(ip);
      }
    }
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  }
}

export async function exitTool(ip: string, isTimesGate: boolean): Promise<void> {
  const state = getDeviceToolsState(ip);
  if (state.exiting) return;
  const fromNoise = state.activeTool === 'noise' || state.noiseEnabled;
  cancelRestore(ip);
  state.exiting = true;
  try {
    await exitDeviceToolMode(ip, isTimesGate, fromNoise);
    stopOtherTicks(state, 'none');
    state.noiseEnabled = false;
    state.activeTool = 'none';
    if (isTimesGate) {
      scheduleRestoreSavedScreens(ip);
    }
    ensureTicker();
  } catch (error) {
    reportWriteFailure(ip, error);
  } finally {
    state.exiting = false;
  }
}
