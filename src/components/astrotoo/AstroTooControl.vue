<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { Refresh, Picture, Connection, Cpu, Setting, SwitchButton, Sunny, Clock } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import ClockConfigDrawer from '../clocks/ClockConfigDrawer.vue';
import PowerScheduleCard from '../times-gate/PowerScheduleCard.vue';
import {
  astrotooGetBrightness,
  astrotooGetCapabilities,
  astrotooGetClockInfo,
  astrotooGetFonts,
  astrotooGetScreenSnapshot,
  astrotooSetBrightness,
  astrotooSetSwitchScreen,
  astrotooSetTime24Flag,
} from '../../api/astrotoo';
import {
  checkClockHasConfig,
  hasClockConfig,
} from '../../composables/useClockConfigCache';
import { reportWriteFailure } from '../../composables/useDeviceStatus';
import type { DivoomDevice } from '../../types/device';
import type {
  AstroTooCapabilities,
  AstroTooClockInfo,
  AstroTooFont,
} from '../../types/astrotoo';

const props = defineProps<{
  device: DivoomDevice;
  deviceIp: string;
}>();

const { t, locale } = useI18n();
const router = useRouter();

const configLanguage = computed(() => (locale.value.toLowerCase().startsWith('zh') ? 'zh-hans' : 'en'));
const activeClockId = computed(() => clockInfo.value?.clock_id ?? 0);
const activeClockHasConfig = computed(() =>
  hasClockConfig(props.device.device_type, props.device.device_id, activeClockId.value, configLanguage.value),
);

const snapshot = ref<string | null>(null);
const clockInfo = ref<AstroTooClockInfo | null>(null);
const capabilities = ref<AstroTooCapabilities | null>(null);
const fonts = ref<AstroTooFont[]>([]);

const isLoadingScreen = ref(false);
const isLoadingMeta = ref(false);
const isLoadingSettings = ref(false);
const screenError = ref('');
const autoRefresh = ref(true);
const configDrawerOpen = ref(false);

const brightnessValue = ref<number | null>(null);
const screenOn = ref<boolean | null>(null);
const lastNonZeroBrightness = ref(80);
const time24Flag = ref<number | undefined>(undefined);

const sliderBrightness = computed({
  get: () => brightnessValue.value ?? 0,
  set: (v: number) => {
    brightnessValue.value = v;
  },
});

const SETTINGS_KEY_PREFIX = 'astrotoo_settings_';

interface CachedAstroTooSettings {
  time24Flag?: 0 | 1;
}

function readCachedSettings(ip: string): CachedAstroTooSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY_PREFIX + ip);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as CachedAstroTooSettings;
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

function writeCachedSettings(ip: string, patch: CachedAstroTooSettings) {
  const next = { ...readCachedSettings(ip), ...patch };
  localStorage.setItem(SETTINGS_KEY_PREFIX + ip, JSON.stringify(next));
}

function loadCachedSettings() {
  if (!props.deviceIp) {
    time24Flag.value = undefined;
    return;
  }
  const cached = readCachedSettings(props.deviceIp);
  time24Flag.value = cached.time24Flag === 0 || cached.time24Flag === 1 ? cached.time24Flag : undefined;
}

let refreshTimer: number | undefined;

const localFontsCount = computed(() => fonts.value.filter((f) => f.available_locally).length);
const activeClockTitle = computed(
  () => clockInfo.value?.clock_name || clockInfo.value?.name_en || clockInfo.value?.name_cn || t('astrotoo.untitled'),
);

async function loadScreen(silent = false) {
  if (!props.deviceIp) return;
  if (!silent) isLoadingScreen.value = true;
  screenError.value = '';
  try {
    const [snap, info] = await Promise.allSettled([
      astrotooGetScreenSnapshot(props.deviceIp, props.device.device_id),
      astrotooGetClockInfo(props.deviceIp, props.device.device_id),
    ]);
    if (snap.status === 'fulfilled') snapshot.value = snap.value;
    if (info.status === 'fulfilled') clockInfo.value = info.value;
    if (snap.status === 'rejected' && info.status === 'rejected') {
      screenError.value = String(snap.reason || info.reason);
    }
  } finally {
    if (!silent) isLoadingScreen.value = false;
  }
}

async function loadSettings() {
  if (!props.deviceIp) return;
  isLoadingSettings.value = true;
  try {
    const b = await astrotooGetBrightness(props.deviceIp, props.device.device_id);
    if (b !== null) {
      brightnessValue.value = b;
      screenOn.value = b > 0;
      if (b > 0) lastNonZeroBrightness.value = b;
    }
  } catch (error) {
    console.warn('Failed to load AstroToo brightness:', error);
  } finally {
    isLoadingSettings.value = false;
  }
}

async function handlePowerChange(on: boolean) {
  if (!props.deviceIp) return;
  const prevOn = screenOn.value;
  screenOn.value = on;
  try {
    await astrotooSetSwitchScreen(props.deviceIp, on, props.device.device_id);
    if (on) {
      window.setTimeout(async () => {
        try {
          const b = await astrotooGetBrightness(props.deviceIp, props.device.device_id);
          if (b !== null && b > 0) {
            brightnessValue.value = b;
            lastNonZeroBrightness.value = b;
          } else if (b === 0) {
            await astrotooSetBrightness(props.deviceIp, lastNonZeroBrightness.value, props.device.device_id);
            brightnessValue.value = lastNonZeroBrightness.value;
          }
        } catch (error) {
          console.warn('Failed to refresh AstroToo brightness after power on:', error);
        }
      }, 300);
      window.setTimeout(() => void loadScreen(true), 600);
    } else {
      brightnessValue.value = 0;
    }
  } catch (error) {
    if (screenOn.value === on) screenOn.value = prevOn;
    reportWriteFailure(props.deviceIp, error);
  }
}

async function handleBrightnessChange(value: number) {
  if (!props.deviceIp) return;
  const prevBrightness = brightnessValue.value;
  const prevOn = screenOn.value;
  brightnessValue.value = value;
  if (value > 0) {
    lastNonZeroBrightness.value = value;
    screenOn.value = true;
  } else {
    screenOn.value = false;
  }
  try {
    await astrotooSetBrightness(props.deviceIp, value, props.device.device_id);
  } catch (error) {
    if (brightnessValue.value === value) {
      brightnessValue.value = prevBrightness;
      screenOn.value = prevOn;
    }
    reportWriteFailure(props.deviceIp, error);
  }
}

async function handleTimeFormatChange(value: number) {
  if (!props.deviceIp) return;
  const prev = time24Flag.value;
  time24Flag.value = value;
  try {
    await astrotooSetTime24Flag(props.deviceIp, value === 1, props.device.device_id);
    writeCachedSettings(props.deviceIp, { time24Flag: value === 1 ? 1 : 0 });
    window.setTimeout(() => void loadScreen(true), 600);
  } catch (error) {
    if (time24Flag.value === value) time24Flag.value = prev;
    reportWriteFailure(props.deviceIp, error);
  }
}

async function loadMeta() {
  if (!props.deviceIp) return;
  isLoadingMeta.value = true;
  try {
    const [caps, fontList] = await Promise.allSettled([
      astrotooGetCapabilities(props.deviceIp, props.device.device_id),
      astrotooGetFonts(props.deviceIp, props.device.device_id),
    ]);
    if (caps.status === 'fulfilled') capabilities.value = caps.value;
    if (fontList.status === 'fulfilled') fonts.value = fontList.value;
  } finally {
    isLoadingMeta.value = false;
  }
}

function handleWatchfaceSelected() {
  window.setTimeout(() => void loadScreen(true), 600);
}

function syncAutoRefresh() {
  if (refreshTimer !== undefined) {
    window.clearInterval(refreshTimer);
    refreshTimer = undefined;
  }
  if (autoRefresh.value) {
    refreshTimer = window.setInterval(() => {
      if (!document.hidden) void loadScreen(true);
    }, 5000);
  }
}

function openEditor() {
  router.push(`/device/${encodeURIComponent(props.deviceIp)}/display`);
}

onMounted(() => {
  loadCachedSettings();
  void loadScreen();
  void loadSettings();
  void loadMeta();
  syncAutoRefresh();
});

watch(autoRefresh, syncAutoRefresh);
watch(
  [activeClockId, () => props.device.device_type, () => props.device.device_id, configLanguage],
  ([id, deviceType, deviceId, lang]) => {
    if (id > 0) void checkClockHasConfig(deviceType, deviceId, id, lang);
  },
  { immediate: true },
);
watch(
  () => props.deviceIp,
  () => {
    loadCachedSettings();
    void loadScreen();
    void loadSettings();
    void loadMeta();
  },
);

onBeforeUnmount(() => {
  if (refreshTimer !== undefined) window.clearInterval(refreshTimer);
});
</script>

<template>
  <div class="control">
    <el-alert v-if="screenError" :title="screenError" type="error" :closable="false" show-icon>
      <el-button size="small" @click="loadScreen()">{{ t('common.retry') }}</el-button>
    </el-alert>

    <div class="columns">
      <div class="col">
        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('astrotoo.control.screenNow') }}</span>
            <div class="header-tools">
              <span class="auto-label app-muted">{{ t('astrotoo.control.autoRefresh') }}</span>
              <el-switch v-model="autoRefresh" size="small" />
              <el-tooltip :content="t('control.refresh')" placement="top">
                <el-button :icon="Refresh" text circle :loading="isLoadingScreen" @click="loadScreen()" />
              </el-tooltip>
            </div>
          </div>
          <div class="app-card-body screen-card-body">
            <div class="snapshot-bezel">
              <img v-if="snapshot" :src="snapshot" :alt="activeClockTitle" draggable="false" />
              <div v-else class="snapshot-empty app-muted">{{ t('astrotoo.control.noSnapshot') }}</div>
            </div>
            <div class="screen-meta">
              <div class="clock-title">{{ activeClockTitle }}</div>
              <div class="clock-tags">
                <el-tag v-if="clockInfo && clockInfo.clock_id > 0" size="small" effect="plain" class="app-mono">
                  #{{ clockInfo.clock_id }}
                </el-tag>
                <el-tag v-if="clockInfo" size="small" type="info" effect="plain">
                  {{ t('astrotoo.control.elementsCount', { n: clockInfo.items.length }) }}
                </el-tag>
                <el-tag size="small" type="info" effect="plain" class="app-mono">480×480</el-tag>
              </div>
              <div class="screen-actions">
                <el-button
                  v-if="activeClockId > 0 && activeClockHasConfig"
                  type="primary"
                  :icon="Setting"
                  @click="configDrawerOpen = true"
                >
                  {{ t('clockConfig.configure') }}
                </el-button>
                <el-button type="primary" plain :icon="Picture" class="open-editor-btn" @click="openEditor">
                  {{ t('astrotoo.control.openEditor') }}
                </el-button>
              </div>
            </div>
          </div>
        </section>

        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('control.screen') }}</span>
            <el-tooltip :content="t('control.refresh')" placement="top">
              <el-button :icon="Refresh" text circle :loading="isLoadingSettings" @click="loadSettings()" />
            </el-tooltip>
          </div>
          <div v-loading="isLoadingSettings && brightnessValue === null && screenOn === null" class="app-card-body">
            <SettingRow :icon="SwitchButton" :title="t('control.power')" :description="t('control.powerDesc')">
              <el-switch :model-value="screenOn === true" @change="(v) => handlePowerChange(Boolean(v))" />
            </SettingRow>
            <SettingRow :icon="Sunny" :title="t('control.brightness')" stacked>
              <div class="brightness">
                <el-slider
                  v-model="sliderBrightness"
                  :min="0"
                  :max="100"
                  :step="5"
                  :disabled="screenOn === false"
                  :format-tooltip="(v: number) => `${v}%`"
                  @change="(v) => handleBrightnessChange(Array.isArray(v) ? v[0] : v)"
                />
                <span class="brightness-value">{{ brightnessValue === null ? '—' : `${brightnessValue}%` }}</span>
              </div>
            </SettingRow>
          </div>
        </section>

        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('control.display') }}</span>
          </div>
          <div class="app-card-body">
            <SettingRow :icon="Clock" :title="t('control.timeFormat')">
              <el-segmented
                :model-value="time24Flag"
                :options="[
                  { label: '12h', value: 0 },
                  { label: '24h', value: 1 },
                ]"
                @change="(v: number) => handleTimeFormatChange(v)"
              />
            </SettingRow>
          </div>
        </section>
      </div>

      <div class="col">
        <PowerScheduleCard
          :device-ip="deviceIp"
          :device-type="device.device_type"
          :device-id="device.device_id"
        />

        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('astrotoo.control.deviceInfo') }}</span>
            <el-tooltip :content="t('control.refresh')" placement="top">
              <el-button :icon="Refresh" text circle :loading="isLoadingMeta" @click="loadMeta" />
            </el-tooltip>
          </div>
          <div class="app-card-body">
            <SettingRow :icon="Connection" :title="t('astrotoo.control.lanEndpoint')">
              <span class="app-mono meta-val">http://{{ deviceIp }}:9000</span>
            </SettingRow>
            <SettingRow v-if="device.device_id" :icon="Cpu" title="DeviceId">
              <span class="app-mono meta-val">{{ device.device_id }}</span>
            </SettingRow>
            <SettingRow :icon="Picture" :title="t('astrotoo.control.fonts')">
              <span class="meta-val">
                {{ fonts.length ? `${localFontsCount} / ${fonts.length}` : '—' }}
              </span>
            </SettingRow>
            <div v-if="capabilities" class="cap-row">
              <el-tag size="small" :type="capabilities.supports_clock_share ? 'success' : 'info'" effect="plain">
                SupportsClockShare: {{ capabilities.supports_clock_share ? '✓' : '—' }}
              </el-tag>
              <el-tag size="small" :type="capabilities.supports_separate_clock_previews ? 'success' : 'info'" effect="plain">
                SeparatePreviews: {{ capabilities.supports_separate_clock_previews ? '✓' : '—' }}
              </el-tag>
            </div>
          </div>
        </section>
      </div>
    </div>

    <ClockConfigDrawer
      v-if="activeClockId > 0 && (activeClockHasConfig || configDrawerOpen)"
      v-model="configDrawerOpen"
      :device="device"
      :device-ip="deviceIp"
      :clock-id="activeClockId"
      :clock-name="activeClockTitle"
      :preview-url="snapshot"
      @applied="handleWatchfaceSelected"
    />
  </div>
</template>

<style scoped>
.control {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.columns {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 16px;
  align-items: start;
  min-height: 120px;
}

.col {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

@media (max-width: 820px) {
  .columns {
    grid-template-columns: 1fr;
  }
}

.header-tools {
  display: flex;
  align-items: center;
  gap: 8px;
}

.auto-label {
  font-size: 12px;
}

.screen-card-body {
  display: flex;
  align-items: center;
  gap: 20px;
  flex-wrap: wrap;
}

.snapshot-bezel {
  width: 156px;
  height: 156px;
  flex-shrink: 0;
  border-radius: 16px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  box-shadow:
    inset 0 0 0 1px rgba(255, 255, 255, 0.08),
    0 10px 26px rgba(0, 0, 0, 0.25);
  display: flex;
  align-items: center;
  justify-content: center;
}

.snapshot-bezel img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.snapshot-empty {
  font-size: 12.5px;
  text-align: center;
  padding: 16px;
}

.screen-meta {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  max-width: 100%;
  flex: 1;
}

.screen-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  max-width: 100%;
}

.screen-actions .el-button + .el-button {
  margin-left: 0;
}

.open-editor-btn {
  max-width: 100%;
}

.clock-title {
  font-size: 16px;
  font-weight: 600;
}

.clock-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.brightness {
  display: flex;
  align-items: center;
  gap: 16px;
}

.brightness .el-slider {
  flex: 1;
}

.brightness-value {
  min-width: 44px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-weight: 600;
}

.meta-val {
  font-size: 13px;
  font-weight: 500;
}

.cap-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 12px;
}
</style>
