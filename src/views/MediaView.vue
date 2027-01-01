<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import {
  Clock,
  Document,
  Headset,
  Monitor,
  VideoPlay,
} from '@element-plus/icons-vue';

import SettingRow from '../components/ui/SettingRow.vue';
import {
  attachMediaView,
  detachMediaView,
  loadMediaSettings,
  mediaSettingsRevision,
  restoreMediaScreen,
  saveMediaSettings,
  showMediaScreen,
  useMediaSession,
} from '../composables/useMediaSession';
import { loadPcMonitorSettings, pcMonitorRevision } from '../composables/usePcMonitorSend';
import { parseDeviceIp } from '../utils/device';
import { buildMediaScreen, mediaPreviewValues, SAMPLE_MEDIA_SESSION } from '../utils/mediaScreen';
import { renderScreen, type RenderedScreen } from '../utils/screenRender';

const { t } = useI18n();
const route = useRoute();
const { session, showing } = useMediaSession();

const deviceIp = computed(() => parseDeviceIp(route.params.id as string) ?? '');

const settings = computed(() => {
  void mediaSettingsRevision.value;
  return deviceIp.value
    ? loadMediaSettings(deviceIp.value)
    : { enabled: false, screenIndex: 4, onlyWhilePlaying: true, showText: true };
});

const pcMonitorConflict = computed(() => {
  void pcMonitorRevision.value;
  if (!deviceIp.value) return false;
  const pm = loadPcMonitorSettings(deviceIp.value);
  return Boolean(pm?.enabled && pm.lcdIndex === settings.value.screenIndex);
});

const isShowing = computed(() => Boolean(deviceIp.value && showing.value[deviceIp.value] !== undefined));

const statusMeta = computed(() => {
  const s = session.value;
  if (!s) return { type: 'info' as const, label: t('media.statusNoMedia') };
  if (!s.supported) return { type: 'info' as const, label: t('media.statusUnsupported') };
  if (!s.active) return { type: 'info' as const, label: t('media.statusNoMedia') };
  if (s.status === 'playing' || s.status === 'changing') {
    return { type: 'success' as const, label: t('media.statusPlaying') };
  }
  if (s.status === 'paused') {
    return { type: 'warning' as const, label: t('media.statusPaused') };
  }
  return { type: 'info' as const, label: t('media.statusStopped') };
});

const displaySession = computed(() =>
  session.value?.active ? session.value : SAMPLE_MEDIA_SESSION,
);

const preview = ref<RenderedScreen | null>(null);
const sending = ref(false);
let renderSeq = 0;

async function renderPreview() {
  const seq = ++renderSeq;
  const active = displaySession.value;
  const screen = buildMediaScreen(active, settings.value.screenIndex, settings.value.showText);
  const rendered = await renderScreen(screen.config, {
    paint: screen.paint,
    values: mediaPreviewValues(active),
  });
  if (seq === renderSeq) preview.value = rendered;
}

watch(
  () => [
    displaySession.value.cover_hash,
    displaySession.value.thumbnail,
    displaySession.value.title,
    displaySession.value.artist,
    displaySession.value.app_name,
    displaySession.value.status,
    settings.value.screenIndex,
    settings.value.showText,
  ],
  () => void renderPreview(),
);

function update<K extends 'enabled' | 'screenIndex' | 'onlyWhilePlaying' | 'showText'>(
  key: K,
  value: boolean | number,
) {
  if (!deviceIp.value) return;
  saveMediaSettings(deviceIp.value, { [key]: value });
}

async function toggleDeviceScreen() {
  if (!deviceIp.value) return;
  sending.value = true;
  try {
    if (isShowing.value) await restoreMediaScreen(deviceIp.value);
    else await showMediaScreen(deviceIp.value);
  } finally {
    sending.value = false;
  }
}

onMounted(() => {
  attachMediaView();
  void renderPreview();
});

onUnmounted(() => {
  detachMediaView();
});
</script>

<template>
  <div class="media-page">
    <el-alert
      v-if="session && !session.supported"
      type="info"
      :title="t('media.windowsOnly')"
      show-icon
      :closable="false"
    />

    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <el-icon class="head-icon"><Headset /></el-icon>
          <span class="app-card-title">{{ t('media.title') }}</span>
        </div>
        <el-tag :type="statusMeta.type" effect="light" round>{{ statusMeta.label }}</el-tag>
      </div>

      <div class="app-card-body">
        <SettingRow
          :icon="Headset"
          :title="t('media.enable')"
          :description="t('media.enableDesc')"
        >
          <el-switch
            :model-value="settings.enabled"
            :disabled="!deviceIp || (session !== null && !session.supported)"
            @change="(v) => update('enabled', Boolean(v))"
          />
        </SettingRow>

        <SettingRow
          :icon="Monitor"
          :title="t('media.screen')"
          :description="t('media.screenDesc')"
        >
          <el-select
            :model-value="settings.screenIndex"
            class="screen-select"
            :disabled="!deviceIp"
            @change="(v) => update('screenIndex', Number(v))"
          >
            <el-option
              v-for="i in 5"
              :key="i - 1"
              :value="i - 1"
              :label="t('media.screenN', { n: i })"
            />
          </el-select>
        </SettingRow>

        <el-alert
          v-if="pcMonitorConflict"
          type="warning"
          :title="t('media.pcMonitorConflict')"
          show-icon
          :closable="false"
          class="inline-alert"
        />

        <SettingRow
          :icon="Clock"
          :title="t('media.onlyWhilePlaying')"
          :description="t('media.onlyWhilePlayingDesc')"
        >
          <el-switch
            :model-value="settings.onlyWhilePlaying"
            :disabled="!deviceIp"
            @change="(v) => update('onlyWhilePlaying', Boolean(v))"
          />
        </SettingRow>

        <SettingRow
          :icon="Document"
          :title="t('media.showText')"
          :description="t('media.showTextDesc')"
        >
          <el-switch
            :model-value="settings.showText"
            :disabled="!deviceIp"
            @change="(v) => update('showText', Boolean(v))"
          />
        </SettingRow>
      </div>
    </section>

    <section class="app-card">
      <div class="app-card-header">
        <span class="app-card-title">{{ t('media.previewTitle') }}</span>
        <el-button
          :icon="VideoPlay"
          :type="isShowing ? 'default' : 'primary'"
          plain
          :loading="sending"
          :disabled="!deviceIp || (session !== null && !session.supported)"
          @click="toggleDeviceScreen"
        >
          {{ isShowing ? t('media.restoreScreen') : t('media.showOnDevice') }}
        </el-button>
      </div>

      <div class="app-card-body">
        <div class="preview-layout">
          <div class="lcd">
            <img
              v-if="preview?.dataUrl"
              :src="preview.dataUrl"
              :alt="t('media.previewTitle')"
              class="lcd-img"
              draggable="false"
            />
          </div>

          <div class="meta">
            <template v-if="session?.active">
              <div class="meta-title">{{ session.title || t('media.unknownTrack') }}</div>
              <div v-if="session.artist" class="meta-artist">{{ session.artist }}</div>
              <div v-if="session.album" class="meta-album app-muted">{{ session.album }}</div>
              <div class="meta-tags">
                <el-tag v-if="session.app_name" size="small" effect="plain" round>
                  {{ session.app_name }}
                </el-tag>
                <el-tag :type="statusMeta.type" size="small" effect="light" round>
                  {{ statusMeta.label }}
                </el-tag>
              </div>
              <p class="app-muted meta-hint">{{ t('media.previewLive') }}</p>
            </template>
            <template v-else>
              <div class="meta-title app-muted">{{ t('media.nothingPlaying') }}</div>
              <p class="app-muted meta-hint">{{ t('media.previewSample') }}</p>
            </template>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.media-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.title-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.head-icon {
  font-size: 18px;
  color: var(--el-color-primary);
}

.screen-select {
  width: 150px;
}

.inline-alert {
  margin: 4px 0 8px;
}

.preview-layout {
  display: flex;
  align-items: center;
  gap: 24px;
  flex-wrap: wrap;
}

.lcd {
  width: 168px;
  height: 168px;
  flex-shrink: 0;
  border-radius: 12px;
  overflow: hidden;
  background: #000;
  box-shadow: 0 0 0 5px var(--app-screen-bezel), 0 10px 24px rgba(0, 0, 0, 0.25);
}

.lcd-img {
  width: 100%;
  height: 100%;
  display: block;
  image-rendering: pixelated;
}

.meta {
  flex: 1;
  min-width: 200px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.meta-title {
  font-size: 18px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--el-text-color-primary);
}

.meta-artist {
  font-size: 14px;
  color: var(--el-text-color-regular);
}

.meta-album {
  font-size: 13px;
}

.meta-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 4px;
}

.meta-hint {
  margin: 8px 0 0;
  font-size: 12.5px;
}
</style>
