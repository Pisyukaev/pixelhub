<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import {
  Refresh,
  Sunny,
  SwitchButton,
  Clock,
  Histogram,
  Picture,
  CopyDocument,
  Upload,
  Connection,
} from '@element-plus/icons-vue';

import {
  btConnect,
  btDisconnect,
  btGetDiagnostic,
  btGetSettings,
  btIsSupported,
  btSendImage,
  btSetBrightness,
  btSetChannel,
  btSetClock,
  btSetLighting,
  btSetTemperatureMode,
  btSyncTime,
} from '../../api/bluetooth';
import SettingRow from '../ui/SettingRow.vue';
import { setBluetoothStatus } from '../../composables/useDeviceStatus';
import type { BtDiagnostic, DivoomDevice } from '../../types/device';
import { btMatrixSizeForModel } from '../../utils/device';

const props = defineProps<{
  address: string;
  device: DivoomDevice | null;
}>();

const { t } = useI18n();

const supported = ref(true);
const busy = ref(false);
const connecting = ref(false);
const loadingSettings = ref(false);
const sendingImage = ref(false);
const error = ref<string | null>(null);
const noReply = ref(false);
const settingsRawHex = ref('');
const diagnostic = ref<BtDiagnostic | null>(null);

const brightness = ref(70);
const lastOnBrightness = ref(70);
const tempFahrenheit = ref(false);
const channel = ref(0);

// Clock options
const clockType = ref(0);
const clockTime24 = ref(true);
const clockShowTime = ref(true);
const clockShowWeather = ref(false);
const clockShowTemp = ref(false);
const clockShowCalendar = ref(false);
const clockColor = ref('#ffffff');

// Lighting options
const lightColor = ref('#ff5500');
const lightBrightness = ref(80);
const lightPowerOn = ref(true);

// Image / GIF
const matrixSize = ref<16 | 32>(btMatrixSizeForModel(props.device?.device_type ?? ''));
const matrixSizeTouched = ref(false);
watch(
  () => props.device?.device_type,
  (deviceType) => {
    if (deviceType && !matrixSizeTouched.value) {
      matrixSize.value = btMatrixSizeForModel(deviceType);
    }
  },
);
const previewDataUrl = ref<string | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const lastImageResult = ref<string | null>(null);

const channelOptions = computed(() => [
  { value: 0, label: t('bluetooth.channels.clock') },
  { value: 1, label: t('bluetooth.channels.lighting') },
  { value: 2, label: t('bluetooth.channels.cloud') },
  { value: 3, label: t('bluetooth.channels.vj') },
  { value: 4, label: t('bluetooth.channels.visualization') },
  { value: 5, label: t('bluetooth.channels.animation') },
  { value: 6, label: t('bluetooth.channels.scoreboard') },
]);

const clockStyleOptions = computed(() => [
  { value: 0, label: t('bluetooth.clockStyles.fullScreen') },
  { value: 1, label: t('bluetooth.clockStyles.rainbow') },
  { value: 2, label: t('bluetooth.clockStyles.withBox') },
  { value: 3, label: t('bluetooth.clockStyles.analogSquare') },
  { value: 4, label: t('bluetooth.clockStyles.fullScreenNegative') },
  { value: 5, label: t('bluetooth.clockStyles.analogRound') },
]);

const isConnected = computed(() => Boolean(diagnostic.value?.connected));
const screenOn = computed(() => brightness.value > 0);

async function refreshDiagnostic() {
  try {
    const diag = await btGetDiagnostic(props.address);
    diagnostic.value = diag;
    setBluetoothStatus(props.address, diag.connected ? 'online' : 'disconnected');
  } catch {
    // Keep last state
  }
}

async function handleConnect() {
  connecting.value = true;
  error.value = null;
  try {
    const diag = await btConnect(props.address);
    diagnostic.value = diag;
    setBluetoothStatus(props.address, diag.connected ? 'online' : 'disconnected');
    await loadSettings();
  } catch (e) {
    error.value = String(e);
    setBluetoothStatus(props.address, 'unreachable');
    await refreshDiagnostic();
  } finally {
    connecting.value = false;
  }
}

async function handleDisconnect() {
  busy.value = true;
  try {
    await btDisconnect(props.address);
    await refreshDiagnostic();
  } finally {
    busy.value = false;
  }
}

async function loadSettings() {
  loadingSettings.value = true;
  error.value = null;
  noReply.value = false;
  try {
    const res = await btGetSettings(props.address);
    settingsRawHex.value = res.raw_hex;
    noReply.value = !res.got_reply;
    if (res.brightness !== null) {
      brightness.value = res.brightness;
      if (res.brightness > 0) lastOnBrightness.value = res.brightness;
    }
    if (res.channel !== null) {
      channel.value = res.channel;
    }
    setBluetoothStatus(props.address, 'online');
  } catch (e) {
    error.value = String(e);
    setBluetoothStatus(props.address, 'unreachable');
  } finally {
    loadingSettings.value = false;
    await refreshDiagnostic();
  }
}

async function runCommand(fn: () => Promise<{ ack_ok: boolean | null }>, successMsg?: string) {
  busy.value = true;
  error.value = null;
  try {
    const res = await fn();
    setBluetoothStatus(props.address, 'online');
    if (res.ack_ok === false) {
      ElMessage.warning(t('bluetooth.commandAckFail'));
    } else if (successMsg) {
      ElMessage.success(successMsg);
    } else if (res.ack_ok === true) {
      ElMessage.success(t('bluetooth.commandAckOk'));
    } else {
      ElMessage.success(t('bluetooth.commandSent'));
    }
  } catch (e) {
    error.value = String(e);
    setBluetoothStatus(props.address, 'unreachable');
    ElMessage.error(String(e));
  } finally {
    busy.value = false;
    await refreshDiagnostic();
  }
}

function handleBrightnessChange(val: number | number[]) {
  const v = Array.isArray(val) ? val[0] : val;
  if (v > 0) lastOnBrightness.value = v;
  void runCommand(() => btSetBrightness(props.address, v));
}

function handlePowerToggle(on: boolean) {
  const target = on ? Math.max(10, lastOnBrightness.value) : 0;
  brightness.value = target;
  void runCommand(() => btSetBrightness(props.address, target));
}

function handleTempUnit(fahrenheit: boolean) {
  tempFahrenheit.value = fahrenheit;
  void runCommand(() => btSetTemperatureMode(props.address, fahrenheit));
}

function handleSyncTime() {
  void runCommand(() => btSyncTime(props.address), t('bluetooth.syncTimeDone'));
}

function handleChannelChange(ch: number) {
  channel.value = ch;
  void runCommand(() => btSetChannel(props.address, ch));
}

function handleApplyClock() {
  void runCommand(() =>
    btSetClock(props.address, {
      time24: clockTime24.value,
      clock_type: clockType.value,
      show_time: clockShowTime.value,
      show_weather: clockShowWeather.value,
      show_temp: clockShowTemp.value,
      show_calendar: clockShowCalendar.value,
      color: clockColor.value,
    }),
  );
}

function handleApplyLighting() {
  void runCommand(() =>
    btSetLighting(props.address, {
      color: lightColor.value,
      brightness: lightBrightness.value,
      pattern: 0,
      power_on: lightPowerOn.value,
    }),
  );
}

function triggerFilePick() {
  fileInput.value?.click();
}

function handleFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => {
    if (typeof reader.result === 'string') {
      previewDataUrl.value = reader.result;
      lastImageResult.value = null;
    }
  };
  reader.readAsDataURL(file);
  input.value = '';
}

function selectPattern(kind: 'red' | 'green' | 'blue' | 'checker' | 'rainbow') {
  const size = matrixSize.value;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  if (kind === 'red') {
    ctx.fillStyle = '#ff0000';
    ctx.fillRect(0, 0, size, size);
  } else if (kind === 'green') {
    ctx.fillStyle = '#00ff00';
    ctx.fillRect(0, 0, size, size);
  } else if (kind === 'blue') {
    ctx.fillStyle = '#0000ff';
    ctx.fillRect(0, 0, size, size);
  } else if (kind === 'checker') {
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        ctx.fillStyle = (x + y) % 2 === 0 ? '#ffffff' : '#000000';
        ctx.fillRect(x, y, 1, 1);
      }
    }
  } else {
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const hue = Math.round(((x + y) / (size * 2 - 2)) * 360);
        ctx.fillStyle = `hsl(${hue}, 100%, 50%)`;
        ctx.fillRect(x, y, 1, 1);
      }
    }
  }
  previewDataUrl.value = canvas.toDataURL('image/png');
  lastImageResult.value = null;
}

async function handleSendImage() {
  if (!previewDataUrl.value) return;
  sendingImage.value = true;
  error.value = null;
  lastImageResult.value = null;
  try {
    const res = await btSendImage(props.address, previewDataUrl.value, matrixSize.value);
    setBluetoothStatus(props.address, 'online');
    if (res.total_frames > 1) {
      const msg = t('bluetooth.imageSentAnim', {
        frames: res.frames_sent,
        total: res.total_frames,
        packets: res.packets_sent,
        size: res.matrix_size,
      });
      lastImageResult.value = res.truncated
        ? `${msg} ${t('bluetooth.imageSentTruncated', { frames: res.frames_sent, total: res.total_frames })}`
        : msg;
    } else {
      lastImageResult.value = t('bluetooth.imageSentStatic', { size: res.matrix_size });
    }
    ElMessage.success(lastImageResult.value);
  } catch (e) {
    error.value = String(e);
    setBluetoothStatus(props.address, 'unreachable');
    ElMessage.error(String(e));
  } finally {
    sendingImage.value = false;
    await refreshDiagnostic();
  }
}

async function copyDiagnostics() {
  const diag = diagnostic.value;
  const lines = [
    '### PixelHub Bluetooth Diagnostics (issue #78)',
    `- Model: ${props.device?.device_type ?? 'Unknown'}`,
    `- Name: ${props.device?.name ?? 'Unknown'}`,
    `- Address: \`${props.address}\``,
    `- Matrix size: ${matrixSize.value}×${matrixSize.value}`,
    `- Platform supported: ${supported.value}`,
    `- Connected: ${diag?.connected ?? false}`,
    `- RFCOMM channel: ${diag?.connect_channel ?? 'n/a'}`,
    `- Last 0x46 reply: ${settingsRawHex.value ? `\`${settingsRawHex.value}\`` : 'none'}`,
    `- Last TX: ${diag?.last_tx_hex ? `\`${diag.last_tx_hex}\`` : 'none'}`,
    `- Last RX: ${diag?.last_rx_hex ? `\`${diag.last_rx_hex}\`` : 'none'}`,
    `- Last error: ${diag?.last_error ?? error.value ?? 'none'}`,
  ];
  try {
    await navigator.clipboard.writeText(lines.join('\n'));
    ElMessage.success(t('bluetooth.diagnosticsCopied'));
  } catch {
    ElMessage.warning(lines.join('\n'));
  }
}

onMounted(async () => {
  supported.value = await btIsSupported();
  await refreshDiagnostic();
});
</script>

<template>
  <div class="bt-control">
    <el-alert
      :title="t('bluetooth.previewBanner')"
      :description="t('bluetooth.previewDesc')"
      type="info"
      :closable="false"
      show-icon
    />

    <el-alert
      v-if="!supported"
      :title="t('bluetooth.unsupported')"
      type="warning"
      :closable="false"
      show-icon
    />

    <el-alert
      v-if="error"
      :title="error"
      :description="t('bluetooth.troubleshootingHint')"
      type="error"
      :closable="false"
      show-icon
    />

    <el-alert
      v-else-if="noReply"
      :title="t('bluetooth.settingsNoReply')"
      type="warning"
      :closable="false"
      show-icon
    />

    <!-- Connection toolbar -->
    <section class="app-card">
      <div class="app-card-body conn-bar">
        <div class="conn-status">
          <el-icon><Connection /></el-icon>
          <span v-if="isConnected">
            {{ t('bluetooth.connected', { channel: diagnostic?.connect_channel || 'RFCOMM' }) }}
          </span>
          <span v-else class="app-muted">{{ t('bluetooth.disconnected') }}</span>
        </div>
        <div class="conn-actions">
          <el-button
            v-if="!isConnected"
            type="primary"
            :loading="connecting"
            :disabled="!supported"
            @click="handleConnect"
          >
            {{ t('bluetooth.connect') }}
          </el-button>
          <el-button v-else :disabled="busy" @click="handleDisconnect">
            {{ t('bluetooth.disconnect') }}
          </el-button>
          <el-button
            :icon="Refresh"
            :loading="loadingSettings"
            :disabled="!supported"
            @click="loadSettings"
          >
            {{ t('control.refresh') }}
          </el-button>
        </div>
      </div>
    </section>

    <div class="grid">
      <!-- Screen & settings -->
      <section class="app-card">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('bluetooth.screenAndSettings') }}</span>
        </div>
        <div class="app-card-body">
          <SettingRow :icon="SwitchButton" :title="t('bluetooth.power')" :description="t('bluetooth.powerDesc')">
            <el-switch
              :model-value="screenOn"
              :disabled="!supported || busy"
              @change="(v) => handlePowerToggle(Boolean(v))"
            />
          </SettingRow>
          <SettingRow :icon="Sunny" :title="t('bluetooth.brightness')" stacked>
            <div class="brightness">
              <el-slider
                v-model="brightness"
                :min="0"
                :max="100"
                :step="5"
                :disabled="!supported || busy"
                :format-tooltip="(v: number) => `${v}%`"
                @change="handleBrightnessChange"
              />
              <span class="brightness-value">{{ brightness }}%</span>
            </div>
          </SettingRow>
          <SettingRow :icon="Histogram" :title="t('bluetooth.temperature')">
            <el-segmented
              :model-value="tempFahrenheit ? 1 : 0"
              :disabled="!supported || busy"
              :options="[
                { label: '°C', value: 0 },
                { label: '°F', value: 1 },
              ]"
              @change="(v: number) => handleTempUnit(v === 1)"
            />
          </SettingRow>
          <SettingRow :icon="Clock" :title="t('bluetooth.deviceTime')">
            <el-button :disabled="!supported || busy" @click="handleSyncTime">
              {{ t('bluetooth.syncTime') }}
            </el-button>
          </SettingRow>
        </div>
      </section>

      <!-- Image & GIF upload -->
      <section class="app-card">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('bluetooth.imageCard') }}</span>
          <el-segmented
            v-model="matrixSize"
            size="small"
            :options="[
              { label: '16×16', value: 16 },
              { label: '32×32', value: 32 },
            ]"
            @change="matrixSizeTouched = true"
          />
        </div>
        <div class="app-card-body image-card">
          <div class="image-preview-row">
            <div class="pixel-box">
              <img v-if="previewDataUrl" :src="previewDataUrl" class="pixel-img" alt="Preview" />
              <el-icon v-else class="pixel-placeholder"><Picture /></el-icon>
            </div>
            <div class="image-controls">
              <input
                ref="fileInput"
                type="file"
                accept="image/png,image/jpeg,image/webp,image/gif,image/bmp"
                class="hidden-input"
                @change="handleFileChange"
              />
              <el-button :icon="Upload" :disabled="!supported" @click="triggerFilePick">
                {{ t('bluetooth.pickImage') }}
              </el-button>
              <div class="patterns-label app-muted">{{ t('bluetooth.quickPatterns') }}</div>
              <div class="patterns">
                <el-button size="small" @click="selectPattern('red')">{{ t('bluetooth.patternRed') }}</el-button>
                <el-button size="small" @click="selectPattern('green')">{{ t('bluetooth.patternGreen') }}</el-button>
                <el-button size="small" @click="selectPattern('blue')">{{ t('bluetooth.patternBlue') }}</el-button>
                <el-button size="small" @click="selectPattern('checker')">{{ t('bluetooth.patternChecker') }}</el-button>
                <el-button size="small" @click="selectPattern('rainbow')">{{ t('bluetooth.patternRainbow') }}</el-button>
              </div>
            </div>
          </div>

          <div class="send-row">
            <el-button
              type="primary"
              :disabled="!supported || !previewDataUrl || busy"
              :loading="sendingImage"
              @click="handleSendImage"
            >
              {{ t('bluetooth.sendImage') }}
            </el-button>
            <span v-if="!previewDataUrl" class="app-muted small-hint">
              {{ t('bluetooth.noImageSelected') }}
            </span>
            <span v-else-if="lastImageResult" class="result-hint">{{ lastImageResult }}</span>
          </div>
        </div>
      </section>

      <!-- Channels, clock & lighting -->
      <section class="app-card full-span">
        <div class="app-card-header">
          <span class="app-card-title">{{ t('bluetooth.channelAndViews') }}</span>
        </div>
        <div class="app-card-body views-body">
          <div class="channel-row">
            <span class="sub-label">{{ t('bluetooth.channel') }}</span>
            <div class="channel-buttons">
              <el-button
                v-for="ch in channelOptions"
                :key="ch.value"
                :type="channel === ch.value ? 'primary' : 'default'"
                size="small"
                :disabled="!supported || busy"
                @click="handleChannelChange(ch.value)"
              >
                {{ ch.label }}
              </el-button>
            </div>
          </div>

          <div class="views-grid">
            <div class="sub-card">
              <div class="sub-title">{{ t('bluetooth.clockSection') }}</div>
              <div class="sub-row">
                <span>{{ t('bluetooth.clockStyle') }}</span>
                <el-select v-model="clockType" size="small" class="style-select">
                  <el-option
                    v-for="opt in clockStyleOptions"
                    :key="opt.value"
                    :label="opt.label"
                    :value="opt.value"
                  />
                </el-select>
              </div>
              <div class="sub-row">
                <span>{{ t('bluetooth.clockFormat') }}</span>
                <el-segmented
                  :model-value="clockTime24 ? 1 : 0"
                  size="small"
                  :options="[
                    { label: '12h', value: 0 },
                    { label: '24h', value: 1 },
                  ]"
                  @change="(v: number) => (clockTime24 = v === 1)"
                />
              </div>
              <div class="sub-checks">
                <el-checkbox v-model="clockShowTime" size="small">{{ t('bluetooth.clockShowTime') }}</el-checkbox>
                <el-checkbox v-model="clockShowWeather" size="small">{{ t('bluetooth.clockShowWeather') }}</el-checkbox>
                <el-checkbox v-model="clockShowTemp" size="small">{{ t('bluetooth.clockShowTemp') }}</el-checkbox>
                <el-checkbox v-model="clockShowCalendar" size="small">{{ t('bluetooth.clockShowCalendar') }}</el-checkbox>
              </div>
              <div class="sub-row">
                <span>{{ t('bluetooth.clockColor') }}</span>
                <el-color-picker v-model="clockColor" size="small" />
              </div>
              <el-button size="small" type="primary" :disabled="!supported || busy" @click="handleApplyClock">
                {{ t('bluetooth.applyClock') }}
              </el-button>
            </div>

            <div class="sub-card">
              <div class="sub-title">{{ t('bluetooth.lightingSection') }}</div>
              <div class="sub-row">
                <span>{{ t('bluetooth.lightingPower') }}</span>
                <el-switch v-model="lightPowerOn" />
              </div>
              <div class="sub-row">
                <span>{{ t('bluetooth.clockColor') }}</span>
                <el-color-picker v-model="lightColor" size="small" />
              </div>
              <div class="sub-row">
                <span>{{ t('bluetooth.brightness') }}</span>
                <div class="brightness mini">
                  <el-slider v-model="lightBrightness" :min="0" :max="100" :step="5" />
                  <span class="brightness-value">{{ lightBrightness }}%</span>
                </div>
              </div>
              <el-button size="small" type="primary" :disabled="!supported || busy" @click="handleApplyLighting">
                {{ t('bluetooth.applyLighting') }}
              </el-button>
            </div>
          </div>
        </div>
      </section>
    </div>

    <!-- Diagnostics -->
    <section class="app-card">
      <div class="app-card-body">
        <el-collapse>
          <el-collapse-item :title="t('bluetooth.diagnostics')" name="diag">
            <dl class="diag-list">
              <dt>{{ t('bluetooth.diagConnected') }}</dt>
              <dd>{{ isConnected ? t('bluetooth.connected', { channel: diagnostic?.connect_channel || 'RFCOMM' }) : t('bluetooth.disconnected') }}</dd>
              <dt>{{ t('bluetooth.diagChannel') }}</dt>
              <dd class="app-mono">{{ diagnostic?.connect_channel || '—' }}</dd>
              <dt>{{ t('bluetooth.diagSettingsRx') }}</dt>
              <dd class="app-mono wrap">{{ settingsRawHex || '—' }}</dd>
              <dt>{{ t('bluetooth.diagLastTx') }}</dt>
              <dd class="app-mono wrap">{{ diagnostic?.last_tx_hex || '—' }}</dd>
              <dt>{{ t('bluetooth.diagLastRx') }}</dt>
              <dd class="app-mono wrap">{{ diagnostic?.last_rx_hex || '—' }}</dd>
              <dt>{{ t('bluetooth.diagLastError') }}</dt>
              <dd class="wrap">{{ diagnostic?.last_error || error || '—' }}</dd>
            </dl>
            <el-button :icon="CopyDocument" size="small" @click="copyDiagnostics">
              {{ t('bluetooth.copyDiagnostics') }}
            </el-button>
          </el-collapse-item>
        </el-collapse>
      </div>
    </section>
  </div>
</template>

<style scoped>
.bt-control {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.conn-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
}

.conn-status {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-weight: 500;
}

.conn-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.conn-actions .el-button + .el-button {
  margin-left: 0;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
  gap: 16px;
  align-items: start;
}

.full-span {
  grid-column: 1 / -1;
}

.brightness {
  display: flex;
  align-items: center;
  gap: 14px;
  width: 100%;
}

.brightness.mini {
  max-width: 220px;
}

.brightness .el-slider {
  flex: 1;
}

.brightness-value {
  min-width: 40px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-weight: 600;
}

.image-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.image-preview-row {
  display: flex;
  gap: 16px;
  align-items: flex-start;
  flex-wrap: wrap;
}

.pixel-box {
  width: 112px;
  height: 112px;
  flex-shrink: 0;
  border-radius: 8px;
  background: var(--app-screen-bezel);
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  border: 1px solid var(--el-border-color-light);
}

.pixel-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  image-rendering: pixelated;
}

.pixel-placeholder {
  font-size: 32px;
  color: rgba(255, 255, 255, 0.35);
}

.image-controls {
  flex: 1;
  min-width: 180px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  align-items: flex-start;
}

.hidden-input {
  display: none;
}

.patterns-label {
  font-size: 12px;
  margin-top: 2px;
}

.patterns {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.patterns .el-button + .el-button {
  margin-left: 0;
}

.send-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
}

.small-hint {
  font-size: 12px;
}

.result-hint {
  font-size: 12px;
  color: var(--el-color-success);
}

.views-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.channel-row {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.sub-label {
  font-size: 13px;
  font-weight: 500;
}

.channel-buttons {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.channel-buttons .el-button + .el-button {
  margin-left: 0;
}

.views-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
  gap: 16px;
}

.sub-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  border-radius: var(--app-radius-sm);
  border: 1px solid var(--el-border-color-lighter);
  background: var(--el-fill-color-lighter);
  align-items: flex-start;
}

.sub-title {
  font-size: 13px;
  font-weight: 600;
}

.sub-card :deep(.el-color-picker__trigger) {
  border-color: var(--el-border-color);
}

.sub-card :deep(.el-color-picker__color) {
  border-color: var(--el-border-color-darker);
}

.sub-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  font-size: 13px;
}

.style-select {
  width: 170px;
}

.sub-checks {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
}

.diag-list {
  display: grid;
  grid-template-columns: 150px 1fr;
  gap: 6px 12px;
  margin: 0 0 12px;
  font-size: 12px;
}

.diag-list dt {
  color: var(--el-text-color-secondary);
}

.diag-list dd {
  margin: 0;
}

.wrap {
  word-break: break-all;
}
</style>
