import { invoke } from '@tauri-apps/api/core';

import type {
  ApiDeviceInfo,
  ApiProfileInfo,
  LocalApiSettingsUpdate,
  LocalApiStatus,
} from '../types/localApi';

export async function getLocalApiStatus(): Promise<LocalApiStatus> {
  return invoke<LocalApiStatus>('get_local_api_status');
}

export async function updateLocalApiSettings(
  settings: LocalApiSettingsUpdate,
): Promise<LocalApiStatus> {
  return invoke<LocalApiStatus>('update_local_api_settings', { settings });
}

export async function regenerateLocalApiToken(): Promise<LocalApiStatus> {
  return invoke<LocalApiStatus>('regenerate_local_api_token');
}

export async function syncLocalApiContext(
  devices: ApiDeviceInfo[],
  profiles: ApiProfileInfo[],
): Promise<void> {
  try {
    await invoke('sync_local_api_context', { devices, profiles });
  } catch (err) {
    console.error('[LocalApi] Failed to sync context:', err);
  }
}

export async function respondLocalApiRequest(
  requestId: number,
  ok: boolean,
  result: unknown = null,
  error: string | null = null,
): Promise<void> {
  try {
    await invoke('respond_local_api_request', {
      requestId,
      ok,
      result,
      error,
    });
  } catch (err) {
    console.error('[LocalApi] Failed to respond to request:', err);
  }
}
