import { invoke } from '@tauri-apps/api/core';
import type {
  ClockConfig,
  ClockConfigUpdateItem,
  StoreCategory,
  StoreClock,
  StoreClockDetail,
} from '../types/clockStore';

export const getStoreCategories = (
  deviceId?: number | null,
  deviceType?: string | null,
  language?: string,
): Promise<StoreCategory[]> =>
  invoke<StoreCategory[]>('get_store_categories', {
    deviceId: deviceId ?? null,
    deviceType: deviceType ?? null,
    language: language ?? null,
  });

export const getStoreClocks = (
  deviceId: number | null | undefined,
  deviceType: string | null | undefined,
  classifyId: number,
  startNum = 1,
  endNum = 48,
  language?: string,
): Promise<StoreClock[]> =>
  invoke<StoreClock[]>('get_store_clocks', {
    deviceId: deviceId ?? null,
    deviceType: deviceType ?? null,
    classifyId,
    startNum,
    endNum,
    language: language ?? null,
  });

export const getStoreClockDetail = (
  deviceId: number | null | undefined,
  deviceType: string | null | undefined,
  clockId: number,
): Promise<StoreClockDetail> =>
  invoke<StoreClockDetail>('get_store_clock_detail', {
    deviceId: deviceId ?? null,
    deviceType: deviceType ?? null,
    clockId,
  });

export const getClockConfig = (
  deviceId: number | null | undefined,
  deviceType: string | null | undefined,
  clockId: number,
  language?: string,
): Promise<ClockConfig> =>
  invoke<ClockConfig>('get_clock_config', {
    deviceId: deviceId ?? null,
    deviceType: deviceType ?? null,
    clockId,
    language: language ?? null,
  });

export const getSubClocks = (
  deviceId: number | null | undefined,
  deviceType: string | null | undefined,
  clockType: number,
  language?: string,
): Promise<StoreClock[]> =>
  invoke<StoreClock[]>('get_sub_clocks', {
    deviceId: deviceId ?? null,
    deviceType: deviceType ?? null,
    clockType,
    language: language ?? null,
  });

export const selectClock = (params: {
  ipAddress: string;
  deviceId?: number | null;
  deviceType?: string | null;
  clockId: number;
  lcdIndex?: number | null;
  lcdIndependence?: number | null;
}): Promise<void> =>
  invoke<void>('select_clock', {
    ipAddress: params.ipAddress,
    deviceId: params.deviceId ?? null,
    deviceType: params.deviceType ?? null,
    clockId: params.clockId,
    lcdIndex: params.lcdIndex ?? null,
    lcdIndependence: params.lcdIndependence ?? null,
  });

export const setClockConfig = (params: {
  ipAddress: string;
  deviceId: number | null | undefined;
  deviceType?: string | null;
  clockId: number;
  items: ClockConfigUpdateItem[];
  applyOnDevice?: boolean;
  lcdIndex?: number | null;
  lcdIndependence?: number | null;
}): Promise<void> =>
  invoke<void>('set_clock_config', {
    ipAddress: params.ipAddress,
    deviceId: params.deviceId ?? null,
    deviceType: params.deviceType ?? null,
    clockId: params.clockId,
    items: params.items,
    applyOnDevice: params.applyOnDevice ?? true,
    lcdIndex: params.lcdIndex ?? null,
    lcdIndependence: params.lcdIndependence ?? null,
  });

export const getActiveClockId = (ipAddress: string): Promise<number | null> =>
  invoke<number | null>('get_active_clock_id', { ipAddress });

export const decodeDialPreview = (fileIdOrUrl: string): Promise<string> =>
  invoke<string>('decode_dial_preview', { fileIdOrUrl });
