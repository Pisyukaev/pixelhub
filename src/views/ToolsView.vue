<script setup lang="ts">
import { computed } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import {
  Back,
  DArrowRight,
  Microphone,
  RefreshLeft,
  VideoPause,
  VideoPlay,
} from '@element-plus/icons-vue';

import SettingRow from '../components/ui/SettingRow.vue';
import { isTimesGate, useDevices } from '../composables/useDevices';
import {
  applyTimerPreset,
  exitTool,
  getDeviceToolsState,
  pausePomodoro,
  pauseStopwatch,
  pauseTimer,
  resetPomodoro,
  resetStopwatch,
  resumePomodoro,
  resumeTimer,
  setNoiseMeter,
  setTimerDuration,
  skipPomodoroPhase,
  startPomodoro,
  startStopwatch,
  startTimer,
  stopTimer,
  updatePomodoroConfig,
} from '../composables/useDeviceTools';
import { parseDeviceIp } from '../utils/device';

const { t } = useI18n();
const route = useRoute();
const { findByRouteId } = useDevices();

const routeId = computed(() => route.params.id as string);
const deviceIp = computed(() => parseDeviceIp(routeId.value) ?? '');
const device = computed(() => findByRouteId(routeId.value));
const isTg = computed(() => !device.value || isTimesGate(device.value));

const maxTimerMinutes = computed(() => (isTg.value ? 99 : 59));

const state = computed(() => getDeviceToolsState(deviceIp.value));

const TIMER_PRESETS = [1, 5, 10, 15, 30];

function pad2(n: number): string {
  return String(Math.floor(n)).padStart(2, '0');
}

function formatDuration(totalSec: number): string {
  const s = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0 ? `${pad2(h)}:${pad2(m)}:${pad2(sec)}` : `${pad2(m)}:${pad2(sec)}`;
}

function formatStopwatch(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const sec = totalSec % 60;
  return `${pad2(h)}:${pad2(m)}:${pad2(sec)}`;
}

const activeToolLabel = computed(() => {
  switch (state.value.activeTool) {
    case 'timer':
      return t('tools.active.timer');
    case 'pomodoro':
      return t('tools.active.pomodoro');
    case 'stopwatch':
      return t('tools.active.stopwatch');
    case 'noise':
      return t('tools.active.noise');
    default:
      return t('tools.active.none');
  }
});

const activeToolTagType = computed(() =>
  state.value.activeTool === 'none' ? 'info' : 'primary',
);

const timerDisplay = computed(() => formatDuration(state.value.timer.remainingSec));
const canStartTimer = computed(() => state.value.timerMinutes * 60 + state.value.timerSeconds > 0);

const pomodoroDisplay = computed(() => formatDuration(state.value.pomodoro.remainingSec));
const pomodoroProgress = computed(() => {
  const total = state.value.pomodoro.totalSec;
  if (total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round(((total - state.value.pomodoro.remainingSec) / total) * 100)));
});

const pomodoroPhaseTag = computed(() => {
  const cycles = state.value.pomodoroConfig.cyclesBeforeLongBreak;
  const doneInRound = state.value.pomodoro.completedWork % cycles;
  if (state.value.pomodoro.phase === 'work') {
    return {
      label: t('tools.pomodoroPhaseWork', { current: doneInRound + 1, total: cycles }),
      type: 'danger' as const,
    };
  }
  if (state.value.pomodoro.phase === 'long_break') {
    return {
      label: t('tools.pomodoroPhaseLongBreak'),
      type: 'success' as const,
    };
  }
  return {
    label: t('tools.pomodoroPhaseShortBreak'),
    type: 'warning' as const,
  };
});

const pomodoroDots = computed(() => {
  const total = state.value.pomodoroConfig.cyclesBeforeLongBreak;
  const done = state.value.pomodoro.completedWork % total;
  const allDone = state.value.pomodoro.phase === 'long_break';
  return Array.from({ length: total }, (_, idx) => ({
    index: idx,
    filled: allDone || idx < done,
    current: !allDone && state.value.pomodoro.phase === 'work' && idx === done,
  }));
});

const stopwatchDisplay = computed(() => formatStopwatch(state.value.stopwatch.elapsedMs));
</script>

<template>
  <div class="tools">
    <section class="app-card status-card">
      <div class="status-body">
        <div class="status-info">
          <div class="status-row">
            <span class="app-card-title">{{ t('tools.title') }}</span>
            <el-tag :type="activeToolTagType" effect="light" round>{{ activeToolLabel }}</el-tag>
          </div>
          <p class="app-muted status-hint">{{ t('tools.fullscreenHint') }}</p>
        </div>
        <el-button
          :icon="Back"
          :loading="state.exiting"
          :disabled="!deviceIp"
          @click="exitTool(deviceIp, isTg)"
        >
          {{ t('tools.returnToDials') }}
        </el-button>
      </div>
    </section>

    <div class="grid">
      <!-- Countdown Timer -->
      <section class="app-card tool-card" :class="{ 'is-active': state.activeTool === 'timer' }">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('tools.timer') }}</span>
          <el-tag v-if="state.timer.status === 'running'" type="success" size="small" effect="light" round>
            {{ t('tools.statusRunning') }}
          </el-tag>
          <el-tag v-else-if="state.timer.status === 'paused'" type="warning" size="small" effect="light" round>
            {{ t('tools.statusPaused') }}
          </el-tag>
          <el-tag v-else-if="state.timer.status === 'finished'" type="danger" size="small" effect="light" round>
            {{ t('tools.statusFinished') }}
          </el-tag>
        </div>
        <div class="app-card-body tool-body">
          <div class="readout">{{ timerDisplay }}</div>

          <div class="preset-row">
            <el-button
              v-for="m in TIMER_PRESETS"
              :key="m"
              size="small"
              round
              :disabled="!deviceIp || state.timer.status === 'running'"
              @click="applyTimerPreset(deviceIp, m, maxTimerMinutes)"
            >
              {{ t('tools.presetMinutes', { m }) }}
            </el-button>
          </div>

          <div class="duration-inputs">
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.minutes') }}</span>
              <el-input-number
                :model-value="state.timerMinutes"
                :min="0"
                :max="maxTimerMinutes"
                :disabled="!deviceIp || state.timer.status === 'running'"
                controls-position="right"
                size="small"
                @change="(v) => setTimerDuration(deviceIp, Number(v ?? 0), state.timerSeconds, maxTimerMinutes)"
              />
            </label>
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.seconds') }}</span>
              <el-input-number
                :model-value="state.timerSeconds"
                :min="0"
                :max="59"
                :disabled="!deviceIp || state.timer.status === 'running'"
                controls-position="right"
                size="small"
                @change="(v) => setTimerDuration(deviceIp, state.timerMinutes, Number(v ?? 0), maxTimerMinutes)"
              />
            </label>
          </div>

          <div class="actions-row">
            <el-button
              v-if="state.timer.status === 'running'"
              type="warning"
              :icon="VideoPause"
              :disabled="!deviceIp"
              @click="pauseTimer(deviceIp)"
            >
              {{ t('tools.pause') }}
            </el-button>
            <el-button
              v-else-if="state.timer.status === 'paused'"
              type="primary"
              :icon="VideoPlay"
              :disabled="!deviceIp"
              @click="resumeTimer(deviceIp)"
            >
              {{ t('tools.resume') }}
            </el-button>
            <el-button
              v-else
              type="primary"
              :icon="VideoPlay"
              :disabled="!deviceIp || !canStartTimer"
              @click="startTimer(deviceIp)"
            >
              {{ t('tools.start') }}
            </el-button>
            <el-button
              :icon="RefreshLeft"
              :disabled="!deviceIp"
              @click="stopTimer(deviceIp)"
            >
              {{ t('tools.stop') }}
            </el-button>
          </div>
        </div>
      </section>

      <!-- Pomodoro -->
      <section class="app-card tool-card" :class="{ 'is-active': state.activeTool === 'pomodoro' }">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('tools.pomodoro') }}</span>
          <el-tag :type="pomodoroPhaseTag.type" size="small" effect="light" round>
            {{ pomodoroPhaseTag.label }}
          </el-tag>
        </div>
        <div class="app-card-body tool-body">
          <div class="readout">{{ pomodoroDisplay }}</div>

          <div class="cycle-dots" :title="t('tools.pomodoroCycles')">
            <span
              v-for="dot in pomodoroDots"
              :key="dot.index"
              class="cycle-dot"
              :class="{ 'is-filled': dot.filled, 'is-current': dot.current }"
            />
          </div>

          <el-progress
            :percentage="pomodoroProgress"
            :show-text="false"
            :stroke-width="6"
            class="pomo-progress"
          />

          <div class="actions-row">
            <el-button
              v-if="state.pomodoro.status === 'running'"
              type="warning"
              :icon="VideoPause"
              :disabled="!deviceIp"
              @click="pausePomodoro(deviceIp)"
            >
              {{ t('tools.pause') }}
            </el-button>
            <el-button
              v-else-if="state.pomodoro.status === 'paused'"
              type="primary"
              :icon="VideoPlay"
              :disabled="!deviceIp"
              @click="resumePomodoro(deviceIp)"
            >
              {{ t('tools.resume') }}
            </el-button>
            <el-button
              v-else
              type="primary"
              :icon="VideoPlay"
              :disabled="!deviceIp"
              @click="startPomodoro(deviceIp)"
            >
              {{ t('tools.start') }}
            </el-button>
            <el-button :icon="DArrowRight" :disabled="!deviceIp" @click="skipPomodoroPhase(deviceIp)">
              {{ t('tools.skip') }}
            </el-button>
            <el-button :icon="RefreshLeft" :disabled="!deviceIp" @click="resetPomodoro(deviceIp)">
              {{ t('tools.reset') }}
            </el-button>
          </div>

          <div class="pomo-config">
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.pomodoroWork') }}</span>
              <el-input-number
                :model-value="state.pomodoroConfig.workMinutes"
                :min="1"
                :max="maxTimerMinutes"
                controls-position="right"
                size="small"
                @change="(v) => updatePomodoroConfig(deviceIp, { workMinutes: Number(v ?? 25) })"
              />
            </label>
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.pomodoroShortBreak') }}</span>
              <el-input-number
                :model-value="state.pomodoroConfig.shortBreakMinutes"
                :min="1"
                :max="59"
                controls-position="right"
                size="small"
                @change="(v) => updatePomodoroConfig(deviceIp, { shortBreakMinutes: Number(v ?? 5) })"
              />
            </label>
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.pomodoroLongBreak') }}</span>
              <el-input-number
                :model-value="state.pomodoroConfig.longBreakMinutes"
                :min="1"
                :max="59"
                controls-position="right"
                size="small"
                @change="(v) => updatePomodoroConfig(deviceIp, { longBreakMinutes: Number(v ?? 15) })"
              />
            </label>
            <label class="num-field">
              <span class="num-label app-muted">{{ t('tools.pomodoroCycles') }}</span>
              <el-input-number
                :model-value="state.pomodoroConfig.cyclesBeforeLongBreak"
                :min="2"
                :max="10"
                controls-position="right"
                size="small"
                @change="(v) => updatePomodoroConfig(deviceIp, { cyclesBeforeLongBreak: Number(v ?? 4) })"
              />
            </label>
          </div>

          <div class="pomo-switch">
            <span class="app-muted pomo-switch-label">{{ t('tools.pomodoroAutoStart') }}</span>
            <el-switch
              :model-value="state.pomodoroConfig.autoStartNext"
              @change="(v) => updatePomodoroConfig(deviceIp, { autoStartNext: Boolean(v) })"
            />
          </div>
        </div>
      </section>

      <!-- Stopwatch -->
      <section class="app-card tool-card" :class="{ 'is-active': state.activeTool === 'stopwatch' }">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('tools.stopwatch') }}</span>
          <el-tag v-if="state.stopwatch.status === 'running'" type="success" size="small" effect="light" round>
            {{ t('tools.statusRunning') }}
          </el-tag>
          <el-tag v-else-if="state.stopwatch.status === 'paused'" type="warning" size="small" effect="light" round>
            {{ t('tools.statusPaused') }}
          </el-tag>
        </div>
        <div class="app-card-body tool-body">
          <div class="readout">{{ stopwatchDisplay }}</div>
          <div class="actions-row">
            <el-button
              v-if="state.stopwatch.status === 'running'"
              type="warning"
              :icon="VideoPause"
              :disabled="!deviceIp"
              @click="pauseStopwatch(deviceIp)"
            >
              {{ t('tools.pause') }}
            </el-button>
            <el-button
              v-else
              type="primary"
              :icon="VideoPlay"
              :disabled="!deviceIp"
              @click="startStopwatch(deviceIp)"
            >
              {{ state.stopwatch.status === 'paused' ? t('tools.resume') : t('tools.start') }}
            </el-button>
            <el-button :icon="RefreshLeft" :disabled="!deviceIp" @click="resetStopwatch(deviceIp)">
              {{ t('tools.reset') }}
            </el-button>
          </div>
        </div>
      </section>

      <!-- Noise Meter -->
      <section class="app-card tool-card" :class="{ 'is-active': state.activeTool === 'noise' }">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('tools.noiseMeter') }}</span>
        </div>
        <div class="app-card-body">
          <SettingRow
            :icon="Microphone"
            :title="t('tools.noiseMeterToggle')"
            :description="t('tools.noiseMeterDesc')"
          >
            <el-switch
              :model-value="state.noiseEnabled"
              :disabled="!deviceIp"
              @change="(v) => setNoiseMeter(deviceIp, Boolean(v), isTg)"
            />
          </SettingRow>
          <el-alert
            v-if="state.noiseEnabled"
            type="info"
            :title="t('tools.noiseMeterMicHint')"
            :closable="false"
            show-icon
            class="noise-mic-alert"
          />
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.tools {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.status-body {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 16px 20px;
  flex-wrap: wrap;
}

.status-info {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.status-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.status-hint {
  margin: 0;
  font-size: 12.5px;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
  gap: 16px;
  align-items: start;
}

.tool-card {
  transition: border-color 0.15s, box-shadow 0.15s;
}

.tool-card.is-active {
  border-color: var(--el-color-primary-light-3);
  box-shadow: 0 0 0 1px var(--el-color-primary-light-5), var(--app-shadow);
}

.tool-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.readout {
  font-family: var(--app-font-mono);
  font-size: 40px;
  font-weight: 700;
  line-height: 1.1;
  letter-spacing: 0.04em;
  font-variant-numeric: tabular-nums;
  text-align: center;
  padding: 12px 0 8px;
  color: var(--el-text-color-primary);
}

.preset-row {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 6px;
}

.duration-inputs {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

.pomo-config {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px 12px;
  padding-top: 6px;
  border-top: 1px solid var(--el-border-color-lighter);
}

.num-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.num-field :deep(.el-input-number) {
  width: 100%;
}

.num-label {
  font-size: 12px;
}

.cycle-dots {
  display: flex;
  justify-content: center;
  gap: 8px;
}

.cycle-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--el-border-color);
  transition: background-color 0.2s, transform 0.2s;
}

.cycle-dot.is-filled {
  background: var(--el-color-primary);
}

.cycle-dot.is-current {
  background: var(--el-color-danger);
  transform: scale(1.2);
}

.pomo-progress {
  margin: -4px 0;
}

.pomo-switch {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.pomo-switch-label {
  font-size: 12.5px;
}

.actions-row {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
}

.noise-mic-alert {
  margin-top: 12px;
}
</style>
