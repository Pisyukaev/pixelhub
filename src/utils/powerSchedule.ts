import { invoke } from '@tauri-apps/api/core';
import { loadKnownDevices } from './knownDevices';

/**
 * Brightness schedule and screens off while the PC is away (#39), per device.
 * Kept here (`power_schedule_<ip>`); the Rust side (power_schedule.rs) keeps a
 * copy in memory and applies it, so it is pushed again on every app start.
 */
export interface PowerSchedule {
  /** Day and night brightness by time. */
  scheduleEnabled: boolean;
  /** `HH:mm`, local time */
  dayStart: string;
  /** 0..100 */
  dayBrightness: number;
  /** `HH:mm`, local time */
  nightStart: string;
  /** 0..100; not used with `nightOff`. */
  nightBrightness: number;
  /** Screens off at night instead of the night brightness. */
  nightOff: boolean;
  /** Screens off while the PC is locked, asleep or its display is off. */
  offWhenIdle: boolean;
}

export const DEFAULT_POWER_SCHEDULE: PowerSchedule = {
  scheduleEnabled: false,
  dayStart: '08:00',
  dayBrightness: 80,
  nightStart: '23:00',
  nightBrightness: 20,
  nightOff: false,
  offWhenIdle: false,
};

const KEY_PREFIX = 'power_schedule_';

export function getPowerSchedule(ip: string): PowerSchedule {
  const raw = localStorage.getItem(KEY_PREFIX + ip);
  if (!raw) return { ...DEFAULT_POWER_SCHEDULE };
  try {
    return { ...DEFAULT_POWER_SCHEDULE, ...(JSON.parse(raw) as Partial<PowerSchedule>) };
  } catch {
    return { ...DEFAULT_POWER_SCHEDULE };
  }
}

/** Whether the schedule does anything at all. */
export function isPowerScheduleActive(s: PowerSchedule): boolean {
  return s.scheduleEnabled || s.offWhenIdle;
}

function minutes(time: string): number {
  const [h, m] = time.split(':').map(Number);
  return ((h || 0) * 60 + (m || 0)) % (24 * 60);
}

/** The Rust struct; field names are kept as they are inside a struct argument. */
function toBackend(s: PowerSchedule) {
  return {
    schedule_enabled: s.scheduleEnabled,
    day_start: minutes(s.dayStart),
    day_brightness: Math.round(s.dayBrightness),
    night_start: minutes(s.nightStart),
    night_brightness: Math.round(s.nightBrightness),
    night_off: s.nightOff,
    off_when_idle: s.offWhenIdle,
  };
}

export interface PowerScheduleDeviceRef {
  device_type?: string | null;
  device_id?: number | null;
}

/** Sends the saved schedule of `ip` to the backend (or clears it there). */
export async function pushPowerSchedule(
  ip: string,
  device?: PowerScheduleDeviceRef | null,
): Promise<void> {
  const schedule = getPowerSchedule(ip);
  const known = device ?? loadKnownDevices().find((d) => d.ip_address === ip) ?? null;
  try {
    await invoke('set_power_schedule', {
      ipAddress: ip,
      schedule: isPowerScheduleActive(schedule) ? toBackend(schedule) : null,
      deviceType: known?.device_type ?? null,
      deviceId: known?.device_id ?? null,
    });
  } catch (e) {
    console.error('Failed to send power schedule:', e);
  }
}

/** Saves the schedule and applies it at once. */
export async function savePowerSchedule(
  ip: string,
  schedule: PowerSchedule,
  device?: PowerScheduleDeviceRef | null,
): Promise<void> {
  if (isPowerScheduleActive(schedule) || localStorage.getItem(KEY_PREFIX + ip)) {
    localStorage.setItem(KEY_PREFIX + ip, JSON.stringify(schedule));
  }
  await pushPowerSchedule(ip, device);
}

/** Pushes every saved schedule to the backend; called once at app start. */
export async function syncPowerSchedules(): Promise<void> {
  const ips = Object.keys(localStorage)
    .filter((k) => k.startsWith(KEY_PREFIX))
    .map((k) => k.slice(KEY_PREFIX.length));
  for (const ip of ips) await pushPowerSchedule(ip);
}
