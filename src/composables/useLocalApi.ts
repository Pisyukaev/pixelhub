import { watch } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { respondLocalApiRequest, syncLocalApiContext } from '../api/localApi';
import { TEXT_IDS } from '../constants';
import type {
  ApiDeviceInfo,
  LocalApiApplyProfilePayload,
  LocalApiRequestEvent,
  LocalApiScreenTextPayload,
} from '../types/localApi';
import type {
  McpAmbientLightEvent,
  McpPcMonitorPayload,
  McpRenderScreenPayload,
  McpSaveAstroTooPayload,
  McpSaveScreenPayload,
} from '../types/mcpServer';
import type { ScreenImage } from '../types/screen';
import {
  createAstroTooId,
  loadAstroTooWatchfaces,
  normalizeAstroTooItem,
  saveAstroTooWatchfaces,
} from '../utils/astrotooStorage';
import { loadKnownDevices } from '../utils/knownDevices';
import { renderAndSendApiText, renderMcpScreen } from '../utils/localApiTextRender';
import { pruneStoredImages } from '../utils/screenImages';
import { useDevices } from './useDevices';
import {
  loadPcMonitorSettings,
  savePcMonitorSettings,
  setPcMonitorEnabled,
} from './usePcMonitorSend';
import {
  applyProfile,
  getAllProfileSummaries,
  profilesRevision,
  readCurrentScreenConfigs,
  screensRevision,
  syncActiveProfileScreens,
} from './useScreenProfiles';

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
        } else if (action === 'mcp_render_screen') {
          const mcpPayload = payload as McpRenderScreenPayload;
          const result = await renderMcpScreen(mcpPayload);
          await respondLocalApiRequest(request_id, true, result);
        } else if (action === 'mcp_save_screen_config') {
          const savePayload = payload as McpSaveScreenPayload;
          const ip = savePayload.device_ip;
          const idx = savePayload.screen_index;
          let image: ScreenImage | undefined;
          if (savePayload.image_stored) {
            image = { type: 'stored', source: savePayload.image_stored, name: 'mcp.png' };
          } else if (savePayload.image_data) {
            const stored = await invoke<string>('store_screen_image_bytes', {
              data: savePayload.image_data,
            });
            image = { type: 'stored', source: stored, name: 'mcp.png' };
          }
          const configs = readCurrentScreenConfigs(ip);
          configs[idx] = {
            screenIndex: idx,
            image,
            texts: savePayload.texts ?? [],
            textIds: TEXT_IDS,
          };
          localStorage.setItem(`screen_configs_${encodeURIComponent(ip)}`, JSON.stringify(configs));
          syncActiveProfileScreens(ip, configs);
          screensRevision.value++;
          void pruneStoredImages();
          await respondLocalApiRequest(request_id, true, { ok: true });
        } else if (action === 'mcp_save_astrotoo_watchface') {
          const savePayload = payload as McpSaveAstroTooPayload;
          const ip = savePayload.device_ip;
          const name = savePayload.name?.trim() || 'PixelHub MCP';
          let backgroundImage: ScreenImage | undefined;
          if (savePayload.background_stored) {
            backgroundImage = { type: 'stored', source: savePayload.background_stored, name: 'mcp.png' };
          } else if (savePayload.background_data) {
            const stored = await invoke<string>('store_screen_image_bytes', {
              data: savePayload.background_data,
            });
            backgroundImage = { type: 'stored', source: stored, name: 'mcp.png' };
          }
          const list = loadAstroTooWatchfaces(ip);
          const existing = list.find(
            (wf) =>
              (savePayload.clock_id && wf.clockId === savePayload.clock_id) || wf.name === name,
          );
          const items = (savePayload.items ?? []).map((item, i) => normalizeAstroTooItem(item, i));
          if (existing) {
            existing.name = name;
            if (savePayload.clock_id) existing.clockId = savePayload.clock_id;
            existing.backgroundColor = savePayload.background_color || existing.backgroundColor;
            if (backgroundImage) existing.backgroundImage = backgroundImage;
            existing.items = items;
            existing.updatedAt = Date.now();
          } else {
            list.unshift({
              id: createAstroTooId(),
              name,
              clockId: savePayload.clock_id ?? 0,
              backgroundColor: savePayload.background_color || '#0f1219',
              ...(backgroundImage ? { backgroundImage } : {}),
              items,
              updatedAt: Date.now(),
            });
          }
          saveAstroTooWatchfaces(ip, list);
          void pruneStoredImages();
          await respondLocalApiRequest(request_id, true, { ok: true });
        } else if (action === 'mcp_pc_monitor') {
          const pcPayload = payload as McpPcMonitorPayload;
          if (pcPayload.disk !== undefined && pcPayload.disk !== null) {
            const existing = loadPcMonitorSettings(pcPayload.device_ip);
            savePcMonitorSettings(pcPayload.device_ip, {
              lcdIndex:
                typeof pcPayload.screen_index === 'number'
                  ? pcPayload.screen_index
                  : (existing?.lcdIndex ?? 0),
              enabled: pcPayload.enabled,
              ...(pcPayload.disk.trim() ? { disk: pcPayload.disk.trim() } : {}),
            });
          }
          await setPcMonitorEnabled(
            pcPayload.device_ip,
            pcPayload.enabled,
            pcPayload.screen_index,
          );
          await respondLocalApiRequest(request_id, true, { ok: true });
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

  try {
    await listen<McpAmbientLightEvent>('mcp-ambient-light-updated', (event) => {
      const { ip_address, light } = event.payload ?? {};
      if (!ip_address || !light) return;
      localStorage.setItem(`ambient_light_${ip_address}`, JSON.stringify(light));
    });
  } catch (err) {
    console.warn('[LocalApi] Could not attach mcp-ambient-light-updated listener:', err);
  }
}
