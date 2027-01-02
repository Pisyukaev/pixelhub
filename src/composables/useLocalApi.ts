import { watch } from 'vue';
import { listen } from '@tauri-apps/api/event';

import { respondLocalApiRequest, syncLocalApiContext } from '../api/localApi';
import type {
  ApiDeviceInfo,
  LocalApiApplyProfilePayload,
  LocalApiRequestEvent,
  LocalApiScreenTextPayload,
} from '../types/localApi';
import { loadKnownDevices } from '../utils/knownDevices';
import { renderAndSendApiText } from '../utils/localApiTextRender';
import { useDevices } from './useDevices';
import { applyProfile, getAllProfileSummaries, profilesRevision } from './useScreenProfiles';

let bridgeInitialized = false;

/** Pushes the current device list and saved profiles to the Rust Local HTTP API server. */
export async function syncLocalApiState(): Promise<void> {
  const { devices } = useDevices();
  const source = devices.value.length > 0 ? devices.value : loadKnownDevices();
  const apiDevices: ApiDeviceInfo[] = source
    .filter((d): d is typeof d & { ip_address: string } => Boolean(d.ip_address))
    .map((d) => ({
      ip_address: d.ip_address,
      name: d.name,
      device_type: d.device_type,
      device_id: d.device_id ?? null,
    }));

  const profiles = getAllProfileSummaries();
  await syncLocalApiContext(apiDevices, profiles);
}

/**
 * Starts keeping the Local HTTP API context in sync and handles WebView-side
 * actions (`screen_text` canvas rendering and `apply_profile` switching).
 */
export async function initLocalApiBridge(): Promise<void> {
  if (bridgeInitialized) return;
  bridgeInitialized = true;

  const { devices } = useDevices();
  watch(
    [devices, profilesRevision],
    () => {
      void syncLocalApiState();
    },
    { deep: true, immediate: true },
  );

  try {
    await listen<LocalApiRequestEvent>('local-api-request', async (event) => {
      const { request_id, action, payload } = event.payload ?? {};
      if (typeof request_id !== 'number') return;

      try {
        if (action === 'screen_text') {
          const textPayload = payload as LocalApiScreenTextPayload;
          await renderAndSendApiText(textPayload);
          await respondLocalApiRequest(request_id, true, { ok: true });
        } else if (action === 'apply_profile') {
          const profilePayload = payload as LocalApiApplyProfilePayload;
          const ok = await applyProfile(profilePayload.device_ip, profilePayload.profile_id);
          if (ok) {
            await respondLocalApiRequest(request_id, true, { ok: true });
          } else {
            await respondLocalApiRequest(
              request_id,
              false,
              null,
              'Failed to apply profile to device',
            );
          }
        } else {
          await respondLocalApiRequest(
            request_id,
            false,
            null,
            `Unknown local API action: ${String(action)}`,
          );
        }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        await respondLocalApiRequest(request_id, false, null, message);
      }
    });
  } catch (err) {
    console.warn('[LocalApi] Could not attach local-api-request listener:', err);
  }
}
