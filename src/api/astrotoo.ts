import { invoke } from '@tauri-apps/api/core';
import type {
  AstroTooCapabilities,
  AstroTooClockConfig,
  AstroTooClockConfigUpdateItem,
  AstroTooClockInfo,
  AstroTooClockItem,
  AstroTooDeviceClock,
  AstroTooFont,
  AstroTooShareResult,
  AstroTooStoreCategory,
  AstroTooStoreClock,
  AstroTooStoreClockDetail,
} from '../types/astrotoo';

export const astrotooGetCapabilities = (
  ipAddress: string,
  deviceId?: number | null,
): Promise<AstroTooCapabilities> =>
  invoke<AstroTooCapabilities>('astrotoo_get_capabilities', {
    ipAddress,
    deviceId: deviceId ?? null,
  });

export const astrotooGetClockInfo = (
  ipAddress: string,
  deviceId?: number | null,
  clockId?: number | null,
): Promise<AstroTooClockInfo> =>
  invoke<AstroTooClockInfo>('astrotoo_get_clock_info', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockId: clockId ?? null,
  });

export const astrotooGetScreenSnapshot = (
  ipAddress: string,
  deviceId?: number | null,
): Promise<string> =>
  invoke<string>('astrotoo_get_screen_snapshot', {
    ipAddress,
    deviceId: deviceId ?? null,
  });

export const astrotooSelectClock = (
  ipAddress: string,
  deviceId: number | null | undefined,
  clockId: number,
): Promise<void> =>
  invoke<void>('astrotoo_select_clock', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockId,
  });

export const astrotooGetFonts = (
  ipAddress: string,
  deviceId?: number | null,
): Promise<AstroTooFont[]> =>
  invoke<AstroTooFont[]>('astrotoo_get_fonts', {
    ipAddress,
    deviceId: deviceId ?? null,
  });

export const astrotooGetDeviceClocks = (
  deviceId: number,
): Promise<AstroTooDeviceClock[]> =>
  invoke<AstroTooDeviceClock[]>('astrotoo_get_device_clocks', { deviceId });

export const astrotooGetStoreCategories = (
  deviceId?: number | null,
  language?: string,
): Promise<AstroTooStoreCategory[]> =>
  invoke<AstroTooStoreCategory[]>('astrotoo_get_store_categories', {
    deviceId: deviceId ?? null,
    language: language ?? null,
  });

export const astrotooGetStoreClocks = (
  deviceId: number | null | undefined,
  classifyId: number,
  startNum = 1,
  endNum = 48,
  language?: string,
): Promise<AstroTooStoreClock[]> =>
  invoke<AstroTooStoreClock[]>('astrotoo_get_store_clocks', {
    deviceId: deviceId ?? null,
    classifyId,
    startNum,
    endNum,
    language: language ?? null,
  });

export const astrotooGetStoreClockDetail = (
  deviceId: number | null | undefined,
  clockId: number,
): Promise<AstroTooStoreClockDetail> =>
  invoke<AstroTooStoreClockDetail>('astrotoo_get_store_clock_detail', {
    deviceId: deviceId ?? null,
    clockId,
  });

export const astrotooGetClockConfig = (
  deviceId: number | null | undefined,
  clockId: number,
  language?: string,
): Promise<AstroTooClockConfig> =>
  invoke<AstroTooClockConfig>('astrotoo_get_clock_config', {
    deviceId: deviceId ?? null,
    clockId,
    language: language ?? null,
  });

export const astrotooGetSubClocks = (
  deviceId: number | null | undefined,
  clockType: number,
  language?: string,
): Promise<AstroTooStoreClock[]> =>
  invoke<AstroTooStoreClock[]>('astrotoo_get_sub_clocks', {
    deviceId: deviceId ?? null,
    clockType,
    language: language ?? null,
  });

export const astrotooSetClockConfig = (params: {
  ipAddress: string;
  deviceId: number | null | undefined;
  clockId: number;
  items: AstroTooClockConfigUpdateItem[];
  applyOnDevice?: boolean;
}): Promise<void> =>
  invoke<void>('astrotoo_set_clock_config', {
    ipAddress: params.ipAddress,
    deviceId: params.deviceId ?? null,
    clockId: params.clockId,
    items: params.items,
    applyOnDevice: params.applyOnDevice ?? true,
  });

export const astrotooCreateWatchface = (
  ipAddress: string,
  deviceId: number | null | undefined,
  clockName: string,
  backgroundData: string,
  items: AstroTooClockItem[],
): Promise<number> =>
  invoke<number>('astrotoo_create_watchface', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockName,
    backgroundData,
    items,
  });

export const astrotooPatchWatchface = (
  ipAddress: string,
  deviceId: number | null | undefined,
  clockId: number,
  clockName: string | null | undefined,
  backgroundData: string | null | undefined,
  items: AstroTooClockItem[],
): Promise<void> =>
  invoke<void>('astrotoo_patch_watchface', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockId,
    clockName: clockName ?? null,
    backgroundData: backgroundData ?? null,
    items,
  });

export const astrotooShareWatchface = (params: {
  ipAddress: string;
  deviceId?: number | null;
  clockId: number;
  clockName: string;
  previewData?: string | null;
  shareToOthers: boolean;
  classifyId?: number | null;
  messageInfo: string;
}): Promise<AstroTooShareResult> =>
  invoke<AstroTooShareResult>('astrotoo_share_watchface', {
    ipAddress: params.ipAddress,
    deviceId: params.deviceId ?? null,
    clockId: params.clockId,
    clockName: params.clockName,
    previewData: params.previewData ?? null,
    shareToOthers: params.shareToOthers,
    classifyId: params.classifyId ?? null,
    messageInfo: params.messageInfo,
  });
