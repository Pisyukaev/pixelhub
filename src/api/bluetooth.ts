import { invoke } from '@tauri-apps/api/core';

import type {
  BtClockOptions,
  BtCommandResult,
  BtDeviceSettings,
  BtDiagnostic,
  BtLightingOptions,
  BtPairedDevice,
  BtSendImageResult,
} from '../types/device';

export const btIsSupported = async (): Promise<boolean> => {
  try {
    return await invoke<boolean>('bt_is_supported');
  } catch {
    return false;
  }
};

export const btListPairedDevices = async (): Promise<BtPairedDevice[]> => {
  return await invoke<BtPairedDevice[]>('bt_list_paired_devices');
};

export const btConnect = async (address: string): Promise<BtDiagnostic> => {
  return await invoke<BtDiagnostic>('bt_connect', { address });
};

export const btDisconnect = async (address: string): Promise<void> => {
  await invoke('bt_disconnect', { address });
};

export const btGetSettings = async (address: string): Promise<BtDeviceSettings> => {
  return await invoke<BtDeviceSettings>('bt_get_settings', { address });
};

export const btSetBrightness = async (address: string, value: number): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_set_brightness', { address, value });
};

export const btSetChannel = async (address: string, channel: number): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_set_channel', { address, channel });
};

export const btSetClock = async (address: string, options: BtClockOptions): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_set_clock', { address, options });
};

export const btSetLighting = async (address: string, options: BtLightingOptions): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_set_lighting', { address, options });
};

export const btSetTemperatureMode = async (address: string, fahrenheit: boolean): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_set_temperature_mode', { address, fahrenheit });
};

export const btSyncTime = async (address: string): Promise<BtCommandResult> => {
  return await invoke<BtCommandResult>('bt_sync_time', { address });
};

export const btSendImage = async (
  address: string,
  imageData: string,
  matrixSize: 16 | 32,
): Promise<BtSendImageResult> => {
  return await invoke<BtSendImageResult>('bt_send_image', { address, imageData, matrixSize });
};

export const btGetDiagnostic = async (address: string): Promise<BtDiagnostic> => {
  return await invoke<BtDiagnostic>('bt_get_diagnostic', { address });
};
