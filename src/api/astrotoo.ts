import { invoke } from '@tauri-apps/api/core';
import type {
  AstroTooCapabilities,
  AstroTooClockInfo,
  AstroTooClockItem,
  AstroTooDeviceClock,
  AstroTooFont,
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
