<script setup lang="ts">
import { computed, ref, onBeforeMount, watch, toRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Promotion } from '@element-plus/icons-vue';
import ScreenEditor from './ScreenEditor.vue';
import ScreenPreview from './ScreenPreview.vue';
import ScreenProfilesBar from './ScreenProfilesBar.vue';
import { TEXT_IDS } from '../../constants';
import { normalizeConfig, sendConfigsToDevice } from '../../utils/screenRender';
import { renderPcMonitorPreview } from '../../utils/deviceScreenRender';
import { pruneStoredImages } from '../../utils/screenImages';
import { useDeviceScreensNow } from '../../composables/useDeviceScreensNow';
import {
  loadPcMonitorSettings,
  pcMonitorRevision,
  setPcMonitorEnabled,
} from '../../composables/usePcMonitorSend';
import {
  restoreDialsForScreens,
  screensRevision,
  syncActiveProfilePcMonitor,
  syncActiveProfileScreens,
} from '../../composables/useScreenProfiles';
import type { ScreenSlotMode } from '../../types/profile';
import type { ScreenConfig, ScreenConfigs } from '../../types/screen';

const SCREEN_COUNT = 5;

const { t } = useI18n();

const props = defineProps<{
  deviceId: string;
  deviceIp: string;
}>();

const activeScreen = ref(0);
const screenConfigs = ref<ScreenConfigs>({});
const isSending = ref(false);
const isSwitchingMode = ref(false);
/** Lets an empty slot stay in "Custom screen" editor mode before an image/text is added. */
const editingCustomScreen = ref<number | null>(null);

const pcMonitorScreen = computed<number | null>(() => {
  void pcMonitorRevision.value;
  const saved = loadPcMonitorSettings(props.deviceIp);
  return saved?.enabled ? saved.lcdIndex : null;
});

function slotModeOf(i: number): ScreenSlotMode {
  if (pcMonitorScreen.value === i) return 'pcMonitor';
  if (!isEmptyConfig(configOf(i)) || editingCustomScreen.value === i) return 'custom';
  return 'dial';
}

function stripCaptionOf(i: number): string | undefined {
  if (pcMonitorScreen.value === i) return t('device.tabs.pcMonitor');
  return isEmptyConfig(configOf(i)) ? tiles.value[i]?.caption : t('screenManager.ownContent');
}

const fallbackPcMonitorPicture = renderPcMonitorPreview();

function stripPictureOf(i: number): string | null {
  if (pcMonitorScreen.value === i) {
    return tiles.value[i]?.picture || fallbackPcMonitorPicture;
  }
  return tiles.value[i]?.picture ?? null;
}

// What the device shows now (composables/useDeviceScreensNow.ts), drawn on
// screens that have nothing of their own here.
const { tiles, dials, dialMode } = useDeviceScreensNow(toRef(props, 'deviceIp'));

function configOf(i: number): ScreenConfig {
  return screenConfigs.value[i] || emptyConfig(i);
}

function isEmptyConfig(config: ScreenConfig): boolean {
  return !config.image && config.texts.length === 0;
}

function emptyConfig(screenIndex: number): ScreenConfig {
  return { screenIndex, texts: [], textIds: TEXT_IDS };
}

function configStorageKey(ip: string): string {
  return `screen_configs_${encodeURIComponent(ip)}`;
}

function loadConfigs() {
  const configs: ScreenConfigs = {};
  const stored = localStorage.getItem(configStorageKey(props.deviceIp));
  if (stored) {
    try {
      Object.assign(configs, JSON.parse(stored));
    } catch (error) {
      console.error('Error loading configs:', error);
    }
  }
  for (let i = 0; i < SCREEN_COUNT; i++) {
    configs[i] = configs[i] ? normalizeConfig(configs[i]) : emptyConfig(i);
  }
  screenConfigs.value = configs;
}

function saveConfigs() {
  try {
    localStorage.setItem(configStorageKey(props.deviceIp), JSON.stringify(screenConfigs.value));
  } catch (error) {
    console.error('Error saving configs:', error);
    ElMessage.error(t('screenManager.configSaveError'));
  }
}

function handleConfigUpdate(screenIndex: number, config: ScreenConfig) {
  const imageChanged = screenConfigs.value[screenIndex]?.image?.source !== config.image?.source;
  screenConfigs.value[screenIndex] = config;
  saveConfigs();
  syncActiveProfileScreens(props.deviceIp, screenConfigs.value);
  // The copy of a replaced or removed picture is deleted if no screen uses it.
  if (imageChanged) pruneStoredImages();
}

async function handleSlotModeChange(screenIndex: number, mode: ScreenSlotMode) {
  if (isSwitchingMode.value || slotModeOf(screenIndex) === mode) return;
  isSwitchingMode.value = true;
  try {
    if (mode === 'dial') {
      editingCustomScreen.value = null;
      const hadCustom = !isEmptyConfig(configOf(screenIndex));
      if (hadCustom) {
        const hadImage = !!screenConfigs.value[screenIndex]?.image;
        screenConfigs.value[screenIndex] = emptyConfig(screenIndex);
        saveConfigs();
        syncActiveProfileScreens(props.deviceIp, screenConfigs.value);
        if (hadImage) void pruneStoredImages();
      }
      if (pcMonitorScreen.value === screenIndex) {
        await setPcMonitorEnabled(props.deviceIp, false);
        syncActiveProfilePcMonitor(props.deviceIp, null);
      }
      if (hadCustom) {
        await restoreDialsForScreens(props.deviceIp, [screenIndex]);
      }
    } else if (mode === 'custom') {
      if (pcMonitorScreen.value === screenIndex) {
        await setPcMonitorEnabled(props.deviceIp, false);
        syncActiveProfilePcMonitor(props.deviceIp, null);
      }
      editingCustomScreen.value = screenIndex;
    } else if (mode === 'pcMonitor') {
      editingCustomScreen.value = null;
      if (!isEmptyConfig(configOf(screenIndex))) {
        const hadImage = !!screenConfigs.value[screenIndex]?.image;
        screenConfigs.value[screenIndex] = emptyConfig(screenIndex);
        saveConfigs();
        syncActiveProfileScreens(props.deviceIp, screenConfigs.value);
        if (hadImage) void pruneStoredImages();
      }
      await setPcMonitorEnabled(props.deviceIp, true, screenIndex);
      syncActiveProfilePcMonitor(props.deviceIp, screenIndex);
    }
  } finally {
    isSwitchingMode.value = false;
  }
}

async function handleSendAllToDevice() {
  isSending.value = true;
  try {
    await sendConfigsToDevice(props.deviceIp, screenConfigs.value);
    ElMessage.success(t('screenManager.allSent'));
  } catch (error) {
    console.error('Error sending configs to device:', error);
    ElMessage.error(t('screenManager.sendError'));
  } finally {
    isSending.value = false;
  }
}

onBeforeMount(loadConfigs);
watch(() => props.deviceIp, () => {
  editingCustomScreen.value = null;
  loadConfigs();
});
watch(screensRevision, () => {
  editingCustomScreen.value = null;
  loadConfigs();
});
watch(activeScreen, () => {
  editingCustomScreen.value = null;
});
</script>

<template>
  <div class="screen-manager">
    <ScreenProfilesBar :device-ip="deviceIp" />

    <section class="app-card">
      <div class="app-card-header">
        <div>
          <div class="app-card-title">{{ t('screenManager.title') }}</div>
          <div class="app-muted hint">{{ t('screenManager.hint') }}</div>
        </div>
        <el-tooltip v-if="dials?.whole" :content="t('deviceScreens.modeHint')" placement="bottom">
          <el-segmented v-model="dialMode" size="small" class="dial-mode" :options="[
            { label: t('deviceScreens.modeWhole', { name: dials.whole.name }), value: 'whole' },
            { label: t('deviceScreens.modeScreens'), value: 'screens' },
          ]" />
        </el-tooltip>
        <el-button type="primary" :icon="Promotion" :loading="isSending" @click="handleSendAllToDevice">
          {{ t('screenManager.sendToDevice') }}
        </el-button>
      </div>

      <div class="app-card-body">
        <div class="device-strip" role="tablist">
          <button v-for="i in SCREEN_COUNT" :key="i" class="strip-screen" :class="{ active: activeScreen === i - 1 }"
            role="tab" :aria-selected="activeScreen === i - 1" @click="activeScreen = i - 1">
            <span class="strip-preview">
              <ScreenPreview
                :config="configOf(i - 1)"
                :scale="88"
                compact
                :device-picture="stripPictureOf(i - 1)"
                :device-picture-dimmed="pcMonitorScreen !== i - 1"
              />
            </span>
            <span class="strip-label">{{ t('screenManager.screenN', { n: i }) }}</span>
            <span class="strip-caption" :title="stripCaptionOf(i - 1)">
              {{ stripCaptionOf(i - 1) }}
            </span>
          </button>
        </div>
      </div>
    </section>

    <ScreenEditor
      :key="`${deviceId}-${activeScreen}-${screensRevision}`"
      :config="configOf(activeScreen)"
      :device-id="deviceId"
      :device-ip="deviceIp"
      :device-tile="tiles[activeScreen]"
      :slot-mode="slotModeOf(activeScreen)"
      :switching-mode="isSwitchingMode"
      @update:config="(config) => handleConfigUpdate(activeScreen, config)"
      @change:slot-mode="(mode) => handleSlotModeChange(activeScreen, mode)"
    />
  </div>
</template>

<style scoped>
.screen-manager {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.hint {
  font-size: 13px;
  margin-top: 2px;
}

.device-strip {
  display: flex;
  justify-content: safe center;
  gap: 14px;
  padding: 18px;
  border-radius: var(--app-radius);
  background:
    radial-gradient(circle at 20% 0%, rgba(124, 124, 240, 0.18), transparent 55%),
    var(--app-screen-bezel);
  overflow-x: auto;
}

.strip-screen {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 6px;
  border: 2px solid transparent;
  border-radius: 14px;
  background: transparent;
  cursor: pointer;
  color: rgba(255, 255, 255, 0.6);
  font: inherit;
  transition: border-color 0.15s, background-color 0.15s;
}

.strip-screen:hover {
  background: rgba(255, 255, 255, 0.04);
}

.strip-screen.active {
  border-color: var(--el-color-primary);
  background: rgba(124, 124, 240, 0.12);
  color: #fff;
}

.strip-preview {
  pointer-events: none;
  border-radius: 10px;
  overflow: hidden;
  display: block;
}

.strip-label {
  font-size: 12px;
  font-weight: 500;
}

.strip-caption {
  max-width: 92px;
  margin-top: -6px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: rgba(255, 255, 255, 0.45);
}

.dial-mode {
  margin-left: auto;
}
</style>
