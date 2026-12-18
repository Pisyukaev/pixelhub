<script setup lang="ts">
import { ref, computed, onMounted, onBeforeUnmount } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpened, Link, Delete, Picture, Plus, Odometer, ArrowDown, WarningFilled, Clock } from '@element-plus/icons-vue';
import ScreenPreview from './ScreenPreview.vue';
import TextElement from './TextElement.vue';
import {
  DEFAULT_DEVICE_FONT,
  DEFAULT_TEXT_ALIGNMENT,
  DEFAULT_TEXT_FONT,
  DEFAULT_TEXT_SIZE,
} from '../../constants';
import { MAX_GIF_FRAMES, SCREEN_SIZE, isLiveText, sendScreen, textBoxHeight } from '../../utils/screenRender';
import { renderPcMonitorPreview } from '../../utils/deviceScreenRender';
import { storeLocalImage } from '../../utils/screenImages';
import type { ScreenTile } from '../../composables/useDeviceScreensNow';
import type { ScreenSlotMode } from '../../types/profile';
import type { ScreenConfig, ScreenImage, TextElement as TextElementType } from '../../types/screen';

const { t } = useI18n();
const router = useRouter();

const props = defineProps<{
  config: ScreenConfig;
  deviceId: string;
  deviceIp: string;
  /** What the device shows on this screen now (useDeviceScreensNow). */
  deviceTile?: ScreenTile;
  slotMode: ScreenSlotMode;
  switchingMode?: boolean;
}>();

const emit = defineEmits<{
  'update:config': [config: ScreenConfig];
  'change:slot-mode': [mode: ScreenSlotMode];
}>();

const imageUrlInput = ref('');
const isLoadingImage = ref(false);
const gifFrames = ref(0);
const isGifShortened = computed(() => gifFrames.value > MAX_GIF_FRAMES);

const localConfig = ref<ScreenConfig>(props.config);

const selectedId = ref<number | null>(null);
const selectedText = computed(() => localConfig.value.texts.find((t) => t.id === selectedId.value) ?? null);
/** The text just added: its field gets the focus. */
const justAddedId = ref<number | null>(null);

// The whole screen (image + texts) is rendered on the PC and sent as one
// picture (utils/screenRender.ts). Text edits are sent shortly after the last
// change, so typing or dragging produces one request instead of dozens.
const SEND_DELAY_MS = 400;
let sendTimer: ReturnType<typeof setTimeout> | undefined;

function scheduleSend() {
  clearTimeout(sendTimer);
  sendTimer = setTimeout(sendNow, SEND_DELAY_MS);
}

async function sendNow() {
  clearTimeout(sendTimer);
  sendTimer = undefined;
  try {
    await sendScreen(props.deviceIp, localConfig.value);
  } catch (error) {
    console.error('Error sending screen:', error);
    ElMessage.error(t('screenEditor.textSendError', { error: String(error) }));
  }
}

onBeforeUnmount(() => {
  // Don't lose the last edit when leaving the page.
  if (sendTimer !== undefined) sendNow();
});

function commit(config: ScreenConfig) {
  localConfig.value = config;
  emit('update:config', config);
}

/** Sends the screen with the new image first and saves it only if that worked. */
async function applyImage(image: ScreenImage): Promise<boolean> {
  isLoadingImage.value = true;
  try {
    const next = { ...localConfig.value, image };
    await sendScreen(props.deviceIp, next);
    clearTimeout(sendTimer); // this send already includes any pending text edit
    sendTimer = undefined;
    commit(next);
    ElMessage.success(t('screenEditor.imageLoaded'));
    return true;
  } catch (error) {
    console.error('Error uploading image:', error);
    ElMessage.error(t('screenEditor.imageLoadError', { error: String(error) }));
    return false;
  } finally {
    isLoadingImage.value = false;
  }
}

async function handleLoadLocalImage() {
  let selected: string | string[] | null;
  try {
    selected = await open({
      multiple: false,
      filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif', 'bmp', 'webp'] }],
    });
  } catch (error) {
    console.error('Error selecting file:', error);
    return;
  }
  if (!selected || Array.isArray(selected)) return;
  // The screen keeps a copy, so moving or deleting the file changes nothing.
  let image: ScreenImage;
  isLoadingImage.value = true;
  try {
    image = await storeLocalImage(selected);
  } catch (error) {
    console.error('Error copying image:', error);
    ElMessage.error(t('screenEditor.imageLoadError', { error: String(error) }));
    isLoadingImage.value = false;
    return;
  }
  await applyImage(image);
}

async function handleLoadImageFromUrl() {
  const url = imageUrlInput.value.trim();
  if (!url) {
    ElMessage.warning(t('screenEditor.enterImageUrl'));
    return;
  }
  if (await applyImage({ type: 'url', source: url })) imageUrlInput.value = '';
}

function handleRemoveImage() {
  commit({ ...localConfig.value, image: undefined });
  scheduleSend();
}

function commitTexts(texts: TextElementType[], textIds = localConfig.value.textIds) {
  commit({ ...localConfig.value, texts, textIds });
  scheduleSend();
}

const canAddText = computed(() => localConfig.value.textIds.length > 0);

/** Adds a line below the last text, styled like it, and opens it for typing. */
function handleAddText() {
  const id = localConfig.value.textIds[0];
  if (id === undefined) return;
  const texts = localConfig.value.texts;
  const last = texts[texts.length - 1];
  const style = last
    ? { font: last.font, fontSize: last.fontSize, color: last.color, deviceFont: last.deviceFont, alignment: last.alignment }
    : {};
  const text: TextElementType = {
    id,
    content: t('textElement.defaultContent'),
    x: 4,
    y: 0,
    font: DEFAULT_TEXT_FONT,
    fontSize: DEFAULT_TEXT_SIZE,
    color: '#FFFFFF',
    alignment: DEFAULT_TEXT_ALIGNMENT,
    deviceFont: DEFAULT_DEVICE_FONT,
    ...style,
  };
  // `x` is the anchor: the left edge, the screen's center or its right edge.
  text.x = text.alignment === 2 ? SCREEN_SIZE / 2 : text.alignment === 3 ? SCREEN_SIZE - 4 : 4;
  const below = texts.reduce((bottom, t) => Math.max(bottom, t.y + textBoxHeight(t)), 0) + 2;
  text.y = texts.length === 0 ? 4 : below + textBoxHeight(text) <= SCREEN_SIZE ? below : 0;

  commitTexts([...texts, text], localConfig.value.textIds.filter((i) => i !== id));
  justAddedId.value = id;
  selectedId.value = id;
}

function handleUpdateText(text: TextElementType) {
  commitTexts(localConfig.value.texts.map((t) => (t.id === text.id ? text : t)));
}

function handleRemoveText(textId: number) {
  if (selectedId.value === textId) selectedId.value = null;
  commitTexts(
    localConfig.value.texts.filter((t) => t.id !== textId),
    [...localConfig.value.textIds, textId].sort((a, b) => a - b),
  );
}

/** Selects a text (null: none). A text left empty is removed when it loses the selection. */
function selectText(textId: number | null) {
  const prev = selectedText.value;
  justAddedId.value = null;
  selectedId.value = textId;
  if (prev && prev.id !== textId && prev.content.trim() === '') handleRemoveText(prev.id);
}

function handleUpdateTextPosition(textId: number, x: number, y: number) {
  commitTexts(localConfig.value.texts.map((t) =>
    t.id === textId ? { ...t, x: Math.round(x), y: Math.round(y) } : t
  ));
}

/** Arrows move the selected text (Shift: by 8 px), Delete removes it, Esc deselects. */
function handleKeydown(e: KeyboardEvent) {
  const text = selectedText.value;
  if (!text) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest('input, textarea, select, [contenteditable="true"], .el-select, .el-slider')) return;
  const step = e.shiftKey ? 8 : 1;
  const moves: Record<string, [number, number]> = {
    ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step],
  };
  const move = moves[e.key];
  if (move) {
    e.preventDefault();
    const clamp = (v: number) => Math.max(0, Math.min(SCREEN_SIZE - 1, v));
    handleUpdateTextPosition(text.id, clamp(text.x + move[0]), clamp(text.y + move[1]));
  } else if (e.key === 'Delete') {
    e.preventDefault();
    handleRemoveText(text.id);
  } else if (e.key === 'Escape') {
    selectText(null);
  }
}

onMounted(() => window.addEventListener('keydown', handleKeydown));
onBeforeUnmount(() => window.removeEventListener('keydown', handleKeydown));

function textLabel(text: TextElementType): string {
  return text.content.trim() || t('textElement.emptyText');
}

const isEmptyScreen = computed(() => !localConfig.value.image && localConfig.value.texts.length === 0);
const fallbackPcMonitorPicture = renderPcMonitorPreview();
/** What the device shows now, drawn dimmed while this screen has nothing of its own (full brightness for PC Monitor). */
const devicePicture = computed(() => {
  if (props.slotMode === 'pcMonitor') {
    return props.deviceTile?.picture || fallbackPcMonitorPicture;
  }
  return isEmptyScreen.value ? props.deviceTile?.picture ?? null : null;
});

const imageSourceLabel = computed(() => {
  const image = localConfig.value.image;
  if (!image) return null;
  if (image.type === 'url') return image.source;
  if (image.type === 'stored') return image.name || t('screenEditor.storedImage');
  return image.source.split(/[\\/]/).pop() ?? image.source;
});
/** Tooltip: the address or path; a stored copy shows the original file name. */
const imageSourceTitle = computed(() => {
  const image = localConfig.value.image;
  return image?.type === 'stored' ? imageSourceLabel.value ?? '' : image?.source ?? '';
});
</script>

<template>
  <section class="screen-editor app-card">
    <div class="preview-pane">
      <ScreenPreview
        :config="localConfig"
        :scale="320"
        :selected-text="selectedText"
        :device-picture="devicePicture"
        :device-picture-dimmed="slotMode !== 'pcMonitor'"
        @update:text-position="handleUpdateTextPosition"
        @text-delete="handleRemoveText"
        @text-click="selectText"
        @gif-frames="gifFrames = $event"
      />
      <span class="app-muted preview-caption">
        {{ t('screenEditor.screenPreview', { n: config.screenIndex + 1 }) }} · 128 × 128
      </span>
      <p v-if="isEmptyScreen && deviceTile" class="app-muted device-now-note">
        {{ t('screenEditor.deviceNow', { name: deviceTile.caption }) }}
      </p>
    </div>

    <div class="controls-pane">
      <div class="slot-mode-bar">
        <span class="app-card-title">{{ t('screenEditor.modeTitle') }}</span>
        <el-segmented
          :model-value="slotMode"
          :disabled="switchingMode"
          :options="[
            { label: t('screenEditor.modeDial'), value: 'dial' },
            { label: t('screenEditor.modeCustom'), value: 'custom' },
            { label: t('screenEditor.modePcMonitor'), value: 'pcMonitor' },
          ]"
          @change="(v) => emit('change:slot-mode', v as ScreenSlotMode)"
        />
      </div>

      <div v-if="slotMode === 'dial'" class="mode-card">
        <div class="mode-card-icon"><el-icon><Clock /></el-icon></div>
        <div class="mode-card-title">{{ t('screenEditor.dialTitle') }}</div>
        <p class="app-muted mode-card-desc">{{ t('screenEditor.dialDesc') }}</p>
        <div class="mode-card-actions">
          <el-button type="primary" plain :icon="Picture" :disabled="switchingMode"
            @click="emit('change:slot-mode', 'custom')">
            {{ t('screenEditor.switchToCustom') }}
          </el-button>
          <el-button :icon="Odometer" :disabled="switchingMode"
            @click="emit('change:slot-mode', 'pcMonitor')">
            {{ t('screenEditor.switchToPcMonitor') }}
          </el-button>
        </div>
      </div>

      <div v-else-if="slotMode === 'pcMonitor'" class="mode-card">
        <div class="mode-card-icon pc"><el-icon><Odometer /></el-icon></div>
        <div class="mode-card-title">{{ t('screenEditor.pcMonitorTitle') }}</div>
        <p class="app-muted mode-card-desc">{{ t('screenEditor.pcMonitorDesc') }}</p>
        <div class="mode-card-actions">
          <el-button type="primary" plain :icon="Odometer"
            @click="router.push(`/device/${deviceId}/system`)">
            {{ t('screenEditor.openPcMonitorTab') }}
          </el-button>
        </div>
      </div>

      <template v-else>
      <div class="app-card-title">{{ t('screenEditor.image') }}</div>

      <div v-if="localConfig.image" class="current-image">
        <el-icon class="current-icon">
          <Picture />
        </el-icon>
        <div class="current-text">
          <div class="app-muted current-label">
            {{ t('screenEditor.current') }}
            <span v-if="gifFrames > 1" class="gif-badge">
              {{ t('screenEditor.gifBadge', { count: Math.min(gifFrames, MAX_GIF_FRAMES) }) }}
            </span>
          </div>
          <div class="current-source" :title="imageSourceTitle">{{ imageSourceLabel }}</div>
        </div>
        <el-tooltip :content="t('screenEditor.removeImage')" placement="top">
          <el-button :icon="Delete" text circle type="danger" @click="handleRemoveImage" />
        </el-tooltip>
      </div>

      <div v-if="localConfig.image && isGifShortened" class="gif-warning">
        <el-icon class="gif-warning-icon"><WarningFilled /></el-icon>
        <span>{{ t('screenEditor.gifShortened', { total: gifFrames, max: MAX_GIF_FRAMES }) }}</span>
      </div>

      <button class="dropzone" :disabled="isLoadingImage" @click="handleLoadLocalImage">
        <el-icon class="dropzone-icon" :class="{ 'is-loading': isLoadingImage }">
          <FolderOpened />
        </el-icon>
        <span class="dropzone-title">{{ t('screenEditor.loadFromComputer') }}</span>
        <span class="app-muted dropzone-hint">{{ t('screenEditor.formats') }}</span>
      </button>

      <div class="divider app-muted"><span>{{ t('screenEditor.orByUrl') }}</span></div>

      <div class="url-row">
        <el-input v-model="imageUrlInput" :prefix-icon="Link" :placeholder="t('screenEditor.imageUrl')" clearable
          @keyup.enter="handleLoadImageFromUrl" />
        <el-button :loading="isLoadingImage" :disabled="!imageUrlInput.trim()" @click="handleLoadImageFromUrl">
          {{ t('screenEditor.load') }}
        </el-button>
      </div>

      <p class="app-muted note">{{ t('screenEditor.instantNote') }}</p>

      <div class="section-divider" />

      <div class="texts-header">
        <div>
          <div class="app-card-title">
            {{ t('textElement.texts') }}
            <span v-if="localConfig.texts.length" class="texts-count">{{ localConfig.texts.length }}</span>
          </div>
          <div class="app-muted texts-hint">{{ t('textElement.listHint') }}</div>
        </div>
        <el-tooltip :disabled="canAddText" :content="t('textElement.noFreeIds')" placement="top">
          <el-button :icon="Plus" type="primary" plain :disabled="!canAddText" @click="handleAddText">
            {{ t('textElement.addText') }}
          </el-button>
        </el-tooltip>
      </div>

      <button v-if="localConfig.texts.length === 0" class="texts-empty" :disabled="!canAddText"
        @click="handleAddText">
        <el-icon><Plus /></el-icon>
        <span>{{ t('textElement.emptyList') }}</span>
      </button>

      <div v-else class="text-list">
        <div v-for="text in localConfig.texts" :key="text.id" class="text-item"
          :class="{ 'is-active': selectedId === text.id }">
          <div class="text-row" role="button" tabindex="0" :aria-expanded="selectedId === text.id"
            @click="selectText(selectedId === text.id ? null : text.id)"
            @keydown.enter.self="selectText(selectedId === text.id ? null : text.id)">
            <span class="swatch" :style="{ background: text.color || '#FFFFFF' }" />
            <el-icon v-if="isLiveText(text)" class="live-icon" :title="t('textElement.liveBadge')">
              <Odometer />
            </el-icon>
            <span class="text-label" :class="{ 'is-empty': !text.content.trim() }">{{ textLabel(text) }}</span>
            <span class="app-mono text-pos">{{ text.x }}, {{ text.y }}</span>
            <el-tooltip :content="t('textElement.delete')" placement="top">
              <el-button :icon="Delete" text circle size="small" type="danger"
                @click.stop="handleRemoveText(text.id)" />
            </el-tooltip>
            <el-icon class="chevron"><ArrowDown /></el-icon>
          </div>
          <div v-if="selectedId === text.id" class="text-body">
            <TextElement :text="text" :autofocus="justAddedId === text.id" @update:text="handleUpdateText" />
          </div>
        </div>
      </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
.slot-mode-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}

.mode-card {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 10px;
  padding: 28px 20px;
  border-radius: var(--app-radius);
  border: 1px dashed var(--el-border-color);
  background: var(--el-fill-color-lighter);
}

.mode-card-icon {
  width: 44px;
  height: 44px;
  border-radius: 12px;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--el-fill-color);
  color: var(--el-text-color-secondary);
  font-size: 22px;
}

.mode-card-icon.pc {
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
}

.mode-card-title {
  font-size: 14.5px;
  font-weight: 600;
  color: var(--el-text-color-primary);
}

.mode-card-desc {
  margin: 0;
  max-width: 380px;
  font-size: 13px;
  line-height: 1.5;
}

.mode-card-actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
  margin-top: 4px;
}

.section-divider {
  height: 1px;
  margin: 6px 0;
  background: var(--el-border-color-lighter);
}

.device-now-note {
  max-width: 320px;
  margin: -8px 0 0;
  font-size: 12.5px;
  text-align: center;
}

.texts-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.texts-count {
  display: inline-block;
  min-width: 18px;
  margin-left: 4px;
  padding: 0 6px;
  border-radius: 9px;
  background: var(--el-fill-color);
  color: var(--el-text-color-secondary);
  font-size: 12px;
  font-weight: 600;
  text-align: center;
}

.texts-hint {
  font-size: 12px;
  margin-top: 2px;
}

.texts-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 18px 16px;
  border: 1.5px dashed var(--el-border-color);
  border-radius: var(--app-radius);
  background: transparent;
  color: var(--el-text-color-secondary);
  font: inherit;
  cursor: pointer;
  transition: border-color 0.15s, color 0.15s;
}

.texts-empty:hover:not(:disabled) {
  border-color: var(--el-color-primary);
  color: var(--el-color-primary);
}

.text-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.text-item {
  border: 1px solid var(--el-border-color-light);
  border-radius: var(--app-radius-sm);
  transition: border-color 0.15s;
}

.text-item.is-active {
  border-color: var(--el-color-primary);
}

.text-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px 6px 12px;
  cursor: pointer;
  border-radius: var(--app-radius-sm);
}

.text-row:hover {
  background: var(--el-fill-color-light);
}

.text-row:focus-visible {
  outline: 2px solid var(--el-color-primary);
  outline-offset: -2px;
}

.swatch {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  border-radius: 4px;
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.25);
}

.live-icon {
  color: var(--el-color-primary);
  flex-shrink: 0;
}

.text-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 500;
}

.text-label.is-empty {
  color: var(--el-text-color-placeholder);
  font-style: italic;
}

.text-pos {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.chevron {
  color: var(--el-text-color-secondary);
  transition: transform 0.15s;
}

.is-active .chevron {
  transform: rotate(180deg);
}

.text-body {
  padding: 4px 12px 12px;
}

.screen-editor {
  display: grid;
  grid-template-columns: auto minmax(280px, 1fr);
  gap: 32px;
  padding: 28px;
}

.preview-pane {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 18px;
  padding: 6px;
}

.preview-caption {
  font-size: 12.5px;
}

.controls-pane {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.current-image {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 8px 10px 14px;
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
}

.current-icon {
  font-size: 20px;
  color: var(--el-color-primary);
}

.current-text {
  flex: 1;
  min-width: 0;
}

.current-label {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  font-size: 12px;
}

.gif-badge {
  flex-shrink: 0;
  white-space: nowrap;
  padding: 0 6px;
  border-radius: 9px;
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
  font-size: 11px;
  font-weight: 600;
}

.gif-warning {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 12px;
  border-radius: var(--app-radius-sm);
  background: var(--el-color-warning-light-9);
  color: var(--el-color-warning-dark-2);
  font-size: 12.5px;
  line-height: 1.4;
}

.gif-warning-icon {
  flex-shrink: 0;
  margin-top: 2px;
  color: var(--el-color-warning);
}

.current-source {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-weight: 500;
}

.dropzone {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 26px 16px;
  border: 1.5px dashed var(--el-border-color);
  border-radius: var(--app-radius);
  background: var(--app-surface-muted);
  color: var(--el-text-color-primary);
  font: inherit;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s;
}

.dropzone:hover:not(:disabled) {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.dropzone:disabled {
  cursor: progress;
  opacity: 0.7;
}

.dropzone-icon {
  font-size: 26px;
  color: var(--el-color-primary);
  margin-bottom: 4px;
}

.dropzone-title {
  font-weight: 600;
}

.dropzone-hint {
  font-size: 12px;
}

.divider {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: 12px;
}

.divider::before,
.divider::after {
  content: '';
  flex: 1;
  height: 1px;
  background: var(--el-border-color-light);
}

.url-row {
  display: flex;
  gap: 8px;
}

.note {
  margin: 0;
  font-size: 12.5px;
}

@media (max-width: 980px) {
  .screen-editor {
    grid-template-columns: 1fr;
  }
}
</style>
