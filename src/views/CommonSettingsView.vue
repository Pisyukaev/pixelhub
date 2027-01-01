<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { Refresh, SwitchButton, Sunny, CopyDocument, Clock, Histogram } from '@element-plus/icons-vue';

import SettingRow from '../components/ui/SettingRow.vue';
import AmbientLightCard from '../components/times-gate/AmbientLightCard.vue';
import PowerScheduleCard from '../components/times-gate/PowerScheduleCard.vue';
import LocalTokenCard from '../components/times-gate/LocalTokenCard.vue';
import AstroTooControl from '../components/astrotoo/AstroTooControl.vue';
import { useDevice } from '../composables/useDevice';
import { useDevices, isTimesGate, isAstroToo } from '../composables/useDevices';
import { reportWriteFailure } from '../composables/useDeviceStatus';
import { invokeCommand } from '../api/times-gate';
import { commands } from '../constants';
import { parseDeviceIp } from '../utils/device';
import { getLocalToken } from '../utils/localToken';
import type { DeviceSettings } from '../types/device';

const { t } = useI18n();
const route = useRoute();

const deviceId = computed(() => route.params.id as string);
const deviceIp = computed(() => parseDeviceIp(deviceId.value) ?? '');

const { settings, isLoadingSettings, settingsError, tokenRequired, fetchDeviceSettings } = useDevice();
const { findByRouteId } = useDevices();

// The ambient light command is checked on a Times Gate only; as with the screen
// editor, it shows for a device whose model isn't known yet.
const device = computed(() => findByRouteId(deviceId.value));
const isAstroTooDevice = computed(() => isAstroToo(device.value));
const isTimesGateDevice = computed(() => isTimesGate(device.value));
const showLight = computed(() => Boolean(deviceIp.value) && !isAstroTooDevice.value && (!device.value || isTimesGateDevice.value));

function reload() {
  if (isAstroTooDevice.value) return;
  fetchDeviceSettings(deviceId.value);
}

onMounted(reload);
watch(isAstroTooDevice, (astro) => {
  if (!astro && !settings.value) reload();
});

const savedToken = ref('');

watch(
  deviceIp,
  (ip) => {
    savedToken.value = ip ? getLocalToken(ip) : '';
  },
  { immediate: true },
);

function handleTokenSaved(value: string) {
  savedToken.value = value;
  reload();
}

type NumericKey = 'light_switch' | 'mirror_flag' | 'time24_flag' | 'temperature_mode' | 'brightness';

async function apply(key: NumericKey, method: (typeof commands)[number], value: number) {
  if (!settings.value) return;
  const previous = settings.value[key];
  (settings.value as DeviceSettings)[key] = value;
  try {
    await invokeCommand(method, { ipAddress: deviceIp.value, value });
  } catch (error) {
    // The control goes back to what the device has, unless another change came since.
    if (settings.value?.[key] === value) (settings.value as DeviceSettings)[key] = previous;
    reportWriteFailure(deviceIp.value, error);
  }
}

function toggle(key: NumericKey, method: (typeof commands)[number], on: boolean, onValue = 1, offValue = 0) {
  return apply(key, method, on ? onValue : offValue);
}

const isOn = computed(() => settings.value?.light_switch === 1);
// Unknown power state (no token) must not lock the slider: only a known "off" does.
const isKnownOff = computed(() => settings.value?.light_switch === 0);
// Two-way binding is required: el-slider's `change` event reports its
// modelValue, so a one-way :model-value makes it send the old brightness.
const brightness = computed({
  get: () => settings.value?.brightness ?? 0,
  set: (v: number) => {
    if (settings.value) settings.value.brightness = v;
  },
});
const isMirror = computed(() => settings.value?.mirror_flag === 1);
// undefined = unknown (no token): no option is highlighted.
const timeFormat = computed(() => settings.value?.time24_flag ?? undefined);
const temperatureMode = computed(() => settings.value?.temperature_mode ?? undefined);
</script>

<template>
  <AstroTooControl v-if="isAstroTooDevice && device && deviceIp" :device="device" :device-ip="deviceIp" />
  <div v-else class="control">
    <el-alert v-if="settingsError" :title="settingsError" type="error" :closable="false" show-icon>
      <el-button size="small" @click="reload">{{ t('common.retry') }}</el-button>
    </el-alert>
    <el-alert v-else-if="tokenRequired" :title="savedToken ? t('control.tokenWrong') : t('control.tokenRequired')"
      :description="t('control.valuesUnknown')" type="warning" :closable="false" show-icon />

    <div v-loading="isLoadingSettings && !settings" class="columns">
      <div class="col">
        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('control.screen') }}</span>
            <el-tooltip :content="t('control.refresh')" placement="top">
              <el-button :icon="Refresh" text circle :loading="isLoadingSettings" @click="reload" />
            </el-tooltip>
          </div>
          <div class="app-card-body">
            <template v-if="settings">
              <SettingRow :icon="SwitchButton" :title="t('control.power')" :description="t('control.powerDesc')">
                <el-switch :model-value="isOn" @change="(v) => toggle('light_switch', 'set_switch_screen', Boolean(v))" />
              </SettingRow>
              <SettingRow :icon="Sunny" :title="t('control.brightness')" stacked>
                <div class="brightness">
                  <el-slider v-model="brightness" :min="0" :max="100" :step="5"
                    :disabled="isKnownOff" :format-tooltip="(v: number) => `${v}%`"
                    @change="(v) => apply('brightness', 'set_brightness', Array.isArray(v) ? v[0] : v)" />
                  <span class="brightness-value">{{ settings.brightness === null ? '—' : `${settings.brightness}%` }}</span>
                </div>
              </SettingRow>
            </template>
            <div v-else-if="!isLoadingSettings" class="placeholder app-muted">{{ t('control.notLoaded') }}</div>
          </div>
        </section>

        <PowerScheduleCard v-if="deviceIp" :device-ip="deviceIp" :device-type="device?.device_type" :device-id="device?.device_id" />

        <LocalTokenCard v-if="showLight && deviceIp" :device-ip="deviceIp" @saved="handleTokenSaved" />
      </div>

      <div class="col">
        <section class="app-card">
          <div class="app-card-header">
            <span class="app-card-title">{{ t('control.display') }}</span>
          </div>
          <div class="app-card-body">
            <template v-if="settings">
              <SettingRow :icon="CopyDocument" :title="t('control.mirror')" :description="t('control.mirrorDesc')">
                <el-switch :model-value="isMirror"
                  @change="(v) => toggle('mirror_flag', 'set_mirror_mode', Boolean(v))" />
              </SettingRow>
              <SettingRow :icon="Clock" :title="t('control.timeFormat')">
                <el-segmented :model-value="timeFormat" :options="[
                  { label: '12h', value: 0 },
                  { label: '24h', value: 1 },
                ]" @change="(v: number) => apply('time24_flag', 'set_24_hours_mode', v)" />
              </SettingRow>
              <SettingRow :icon="Histogram" :title="t('control.temperature')">
                <el-segmented :model-value="temperatureMode" :options="[
                  { label: '°C', value: 0 },
                  { label: '°F', value: 1 },
                ]" @change="(v: number) => apply('temperature_mode', 'set_temperature_mode', v)" />
              </SettingRow>
            </template>
            <div v-else-if="!isLoadingSettings" class="placeholder app-muted">{{ t('control.notLoaded') }}</div>
          </div>
        </section>

        <AmbientLightCard v-if="showLight" :device-ip="deviceIp" />

        <LocalTokenCard v-if="!showLight && deviceIp" :device-ip="deviceIp" @saved="handleTokenSaved" />
      </div>
    </div>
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

.placeholder {
  padding: 24px 0;
  text-align: center;
}
</style>
