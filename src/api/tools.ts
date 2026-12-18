import { invoke } from '@tauri-apps/api/core';

/** `0` = pause, `1` = start/resume, `2` = reset (`Tools/SetStopWatch`). */
export type StopwatchStatus = 0 | 1 | 2;

export const setDeviceTimer = (
  ipAddress: string,
  minute: number,
  second: number,
  running: boolean,
): Promise<void> =>
  invoke('set_timer', { ipAddress, minute, second, running });

export const setDeviceStopwatch = (
  ipAddress: string,
  status: StopwatchStatus,
): Promise<void> =>
  invoke('set_stopwatch', { ipAddress, status });

export const setDeviceNoiseStatus = (
  ipAddress: string,
  enabled: boolean,
): Promise<void> =>
  invoke('set_noise_status', { ipAddress, enabled });

export const exitDeviceToolMode = (
  ipAddress: string,
  isTimesGate: boolean,
  fromNoiseMeter: boolean,
): Promise<void> =>
  invoke('exit_tool_mode', { ipAddress, isTimesGate, fromNoiseMeter });
