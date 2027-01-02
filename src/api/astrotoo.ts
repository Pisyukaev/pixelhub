import { invoke } from '@tauri-apps/api/core';
import type {
  AstroTooCapabilities,
  AstroTooClockInfo,
  AstroTooClockItem,
  AstroTooDeviceClock,
  AstroTooFont,
  AstroTooItemAssetUpload,
  AstroTooShareResult,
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

export const astrotooCreateWatchface = (
  ipAddress: string,
  deviceId: number | null | undefined,
  clockName: string,
  backgroundData: string,
  items: Omit<AstroTooClockItem, 'localAsset'>[],
  backgroundColor?: string | null,
  itemAssets?: AstroTooItemAssetUpload[],
): Promise<number> =>
  invoke<number>('astrotoo_create_watchface', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockName,
    backgroundData,
    items,
    backgroundColor: backgroundColor ?? null,
    itemAssets: itemAssets && itemAssets.length > 0 ? itemAssets : null,
  });

export const astrotooPatchWatchface = (
  ipAddress: string,
  deviceId: number | null | undefined,
  clockId: number,
  clockName: string | null | undefined,
  backgroundData: string | null | undefined,
  items: Omit<AstroTooClockItem, 'localAsset'>[],
  backgroundColor?: string | null,
  itemAssets?: AstroTooItemAssetUpload[],
): Promise<void> =>
  invoke<void>('astrotoo_patch_watchface', {
    ipAddress,
    deviceId: deviceId ?? null,
    clockId,
    clockName: clockName ?? null,
    backgroundData: backgroundData ?? null,
    items,
    backgroundColor: backgroundColor ?? null,
    itemAssets: itemAssets && itemAssets.length > 0 ? itemAssets : null,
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

export const astrotooGetBrightness = (
  ipAddress: string,
  deviceId?: number | null,
): Promise<number | null> =>
  invoke<number | null>('astrotoo_get_brightness', {
    ipAddress,
    deviceId: deviceId ?? null,
  });

export const astrotooSetBrightness = (
  ipAddress: string,
  brightness: number,
  deviceId?: number | null,
): Promise<void> =>
  invoke<void>('astrotoo_set_brightness', {
    ipAddress,
    deviceId: deviceId ?? null,
    brightness,
  });

export const astrotooSetSwitchScreen = (
  ipAddress: string,
  on: boolean,
  deviceId?: number | null,
): Promise<void> =>
  invoke<void>('astrotoo_set_switch_screen', {
    ipAddress,
    deviceId: deviceId ?? null,
    on,
  });

export const astrotooSetTime24Flag = (
  ipAddress: string,
  is24h: boolean,
  deviceId?: number | null,
): Promise<void> =>
  invoke<void>('astrotoo_set_time24_flag', {
    ipAddress,
    deviceId: deviceId ?? null,
    is24h,
  });
