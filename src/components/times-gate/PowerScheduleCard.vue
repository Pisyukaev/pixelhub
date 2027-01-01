<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { Lock, Moon, Sunny, SwitchButton, Timer } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import {
  getPowerSchedule,
  savePowerSchedule,
  type PowerSchedule,
} from '../../utils/powerSchedule';

const props = defineProps<{
  deviceIp: string;
  deviceType?: string | null;
  deviceId?: number | null;
}>();
const { t } = useI18n();

const schedule = ref<PowerSchedule>(getPowerSchedule(props.deviceIp));

watch(
  () => props.deviceIp,
  (ip) => {
    schedule.value = getPowerSchedule(ip);
  },
);

function update(change: Partial<PowerSchedule>) {
  schedule.value = { ...schedule.value, ...change };
  const deviceRef =
    props.deviceType !== undefined || props.deviceId !== undefined
      ? { device_type: props.deviceType, device_id: props.deviceId }
      : undefined;
  savePowerSchedule(props.deviceIp, schedule.value, deviceRef);
}

// el-slider's `change` reports its modelValue, so it needs a two-way binding.
const dayBrightness = computed({
  get: () => schedule.value.dayBrightness,
  set: (v: number) => {
    schedule.value.dayBrightness = v;
  },
});
const nightBrightness = computed({
  get: () => schedule.value.nightBrightness,
  set: (v: number) => {
    schedule.value.nightBrightness = v;
  },
});

const sliderValue = (v: number | number[]) => (Array.isArray(v) ? v[0] : v);
const sameTimes = computed(() => schedule.value.dayStart === schedule.value.nightStart);
</script>

<template>
  <section class="app-card">
    <div class="app-card-header">
      <span class="app-card-title">{{ t('control.schedule') }}</span>
    </div>
    <div class="app-card-body">
      <SettingRow :icon="Timer" :title="t('control.scheduleBrightness')"
        :description="t('control.scheduleBrightnessDesc')">
        <el-switch :model-value="schedule.scheduleEnabled"
          @change="(v) => update({ scheduleEnabled: Boolean(v) })" />
      </SettingRow>

      <template v-if="schedule.scheduleEnabled">
        <SettingRow :icon="Sunny" :title="t('control.scheduleDay')" stacked>
          <div class="period">
            <el-time-select :model-value="schedule.dayStart" start="00:00" end="23:30" step="00:30"
              :clearable="false" class="time" @change="(v: string) => v && update({ dayStart: v })" />
            <el-slider v-model="dayBrightness" :min="5" :max="100" :step="5"
              :format-tooltip="(v: number) => `${v}%`"
              @change="(v) => update({ dayBrightness: sliderValue(v) })" />
            <span class="value">{{ schedule.dayBrightness }}%</span>
          </div>
        </SettingRow>
        <SettingRow :icon="Moon" :title="t('control.scheduleNight')" stacked>
          <div class="period">
            <el-time-select :model-value="schedule.nightStart" start="00:00" end="23:30" step="00:30"
              :clearable="false" class="time" @change="(v: string) => v && update({ nightStart: v })" />
            <template v-if="!schedule.nightOff">
              <el-slider v-model="nightBrightness" :min="5" :max="100" :step="5"
                :format-tooltip="(v: number) => `${v}%`"
                @change="(v) => update({ nightBrightness: sliderValue(v) })" />
              <span class="value">{{ schedule.nightBrightness }}%</span>
            </template>
            <span v-else class="app-muted off-note">{{ t('control.scheduleScreensOff') }}</span>
          </div>
          <div v-if="sameTimes" class="warning">{{ t('control.scheduleSameTimes') }}</div>
        </SettingRow>
        <SettingRow :icon="SwitchButton" :title="t('control.scheduleNightOff')" :description="t('control.scheduleNightOffDesc')">
          <el-switch :model-value="schedule.nightOff" @change="(v) => update({ nightOff: Boolean(v) })" />
        </SettingRow>
      </template>

      <SettingRow :icon="Lock" :title="t('control.offWhenIdle')" :description="t('control.offWhenIdleDesc')">
        <el-switch :model-value="schedule.offWhenIdle" @change="(v) => update({ offWhenIdle: Boolean(v) })" />
      </SettingRow>
    </div>
  </section>
</template>

<style scoped>
.period {
  display: flex;
  align-items: center;
  gap: 16px;
}

.period .el-slider {
  flex: 1;
}

.time {
  width: 110px;
  flex-shrink: 0;
}

.value {
  min-width: 44px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-weight: 600;
}

.off-note {
  font-size: 13px;
}

.warning {
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-color-warning);
}
</style>
