<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage, ElMessageBox } from 'element-plus';
import { open, save } from '@tauri-apps/plugin-dialog';
import { readTextFile, writeTextFile } from '@tauri-apps/plugin-fs';
import {
  Plus,
  Download,
  Upload,
  Delete,
  CopyDocument,
  FolderOpened,
  Link,
  Picture,
  ArrowDown,
  Promotion,
  Monitor,
} from '@element-plus/icons-vue';

import AstroTooPreview from './AstroTooPreview.vue';
import AstroTooThumb from './AstroTooThumb.vue';
import {
  astrotooCreateWatchface,
  astrotooGetCapabilities,
  astrotooGetClockInfo,
  astrotooGetFonts,
  astrotooPatchWatchface,
  astrotooShareWatchface,
} from '../../api/astrotoo';
import { selectClock } from '../../api/clockStore';
import {
  ASTROTOO_ALIGN_OPTIONS,
  ASTROTOO_CANVAS_SIZE,
  ASTROTOO_DISP_PRESETS,
  ASTROTOO_FALLBACK_FONTS,
  type AstroTooDispPreset,
} from '../../constants';
import { reportWriteFailure } from '../../composables/useDeviceStatus';
import {
  createAstroTooId,
  createDefaultWatchface,
  exportWatchfaceJson,
  importWatchfaceJson,
  loadAstroTooWatchfaces,
  normalizeAstroTooItem,
  saveAstroTooWatchfaces,
  toWireAstroTooItems,
} from '../../utils/astrotooStorage';
import {
  assetCacheKey,
  formatAssetSize,
  isAstroTooAssetDisp,
  loadAstroTooAsset,
  pickNextImageSlotDisp,
  type LoadedAstroTooAsset,
} from '../../utils/astrotooAssets';
import { renderAstroTooAppPreview, renderAstroTooBackground } from '../../utils/astrotooRender';
import { pruneStoredImages, storeLocalImage } from '../../utils/screenImages';
import type { DivoomDevice } from '../../types/device';
import type {
  AstroTooCapabilities,
  AstroTooClockItem,
  AstroTooFont,
  AstroTooItemAssetUpload,
  SavedAstroTooWatchface,
} from '../../types/astrotoo';
import type { ScreenImage } from '../../types/screen';

const props = defineProps<{
  device: DivoomDevice;
  deviceIp: string;
}>();

const { t } = useI18n();
const route = useRoute();

const watchfaces = ref<SavedAstroTooWatchface[]>([]);
const activeId = ref('');
const selectedIndex = ref<number | null>(null);
const imageUrlInput = ref('');
const itemAssetUrlInput = ref('');
const addElementOpen = ref(false);
const assetMetaByKey = ref<Record<string, LoadedAstroTooAsset>>({});

const capabilities = ref<AstroTooCapabilities | null>(null);
const deviceFonts = ref<AstroTooFont[]>([]);

const isLoadingImage = ref(false);
const isLoadingFromDevice = ref(false);
const isPushing = ref(false);
const isShowing = ref(false);
const isUploading = ref(false);

// Share dialog state
const shareDialogVisible = ref(false);
const shareToOthers = ref(false);
const shareClassifyId = ref<number | undefined>(undefined);
const shareMessageInfo = ref('');

const active = computed<SavedAstroTooWatchface | null>(
  () => watchfaces.value.find((w) => w.id === activeId.value) ?? watchfaces.value[0] ?? null,
);

const fontOptions = computed(() => {
  if (deviceFonts.value.length > 0) {
    return deviceFonts.value.map((f) => ({
      id: f.id,
      label: `${f.name || `Font ${f.id}`} (#${f.id})${f.available_locally ? ' •' : ''}`,
    }));
  }
  return ASTROTOO_FALLBACK_FONTS.map((f) => ({ id: f.id, label: `${f.name} (#${f.id})` }));
});

const presetGroups = computed(() => {
  const groups: Record<AstroTooDispPreset['group'], AstroTooDispPreset[]> = {
    image: [],
    time: [],
    date: [],
    weather: [],
    text: [],
  };
  for (const p of ASTROTOO_DISP_PRESETS) groups[p.group].push(p);
  return groups;
});

function persist() {
  saveAstroTooWatchfaces(props.deviceIp, watchfaces.value);
}

function loadForDevice() {
  const loaded = loadAstroTooWatchfaces(props.deviceIp);
  if (loaded.length === 0) {
    const starter = createDefaultWatchface(t('astrotoo.editor.defaultName'));
    watchfaces.value = [starter];
    persist();
  } else {
    watchfaces.value = loaded;
  }
  const requested = typeof route.query.watchface === 'string' ? route.query.watchface : '';
  activeId.value = watchfaces.value.some((w) => w.id === requested) ? requested : watchfaces.value[0].id;
  selectedIndex.value = null;
}

async function loadDeviceMeta() {
  const [caps, fonts] = await Promise.allSettled([
    astrotooGetCapabilities(props.deviceIp, props.device.device_id),
    astrotooGetFonts(props.deviceIp, props.device.device_id),
  ]);
  if (caps.status === 'fulfilled') capabilities.value = caps.value;
  if (fonts.status === 'fulfilled') deviceFonts.value = fonts.value;
}

function touchActive() {
  if (active.value) active.value.updatedAt = Date.now();
  persist();
}

function handleNew() {
  const wf = createDefaultWatchface(t('astrotoo.editor.newName', { n: watchfaces.value.length + 1 }));
  watchfaces.value.push(wf);
  activeId.value = wf.id;
  selectedIndex.value = null;
  persist();
}

function handleDuplicate() {
  if (!active.value) return;
  const copy: SavedAstroTooWatchface = {
    ...JSON.parse(JSON.stringify(active.value)),
    id: createAstroTooId(),
    name: `${active.value.name} (${t('astrotoo.editor.copySuffix')})`,
    clockId: 0,
    updatedAt: Date.now(),
  };
  watchfaces.value.push(copy);
  activeId.value = copy.id;
  persist();
}

async function handleDelete() {
  if (!active.value) return;
  try {
    await ElMessageBox.confirm(
      t('astrotoo.editor.deleteConfirm', { name: active.value.name }),
      t('astrotoo.editor.delete'),
      { type: 'warning', confirmButtonText: t('astrotoo.editor.delete'), cancelButtonText: t('common.cancel') },
    );
  } catch {
    return;
  }
  const hadImage =
    !!active.value.backgroundImage ||
    active.value.items.some((item) => !!item.localAsset);
  watchfaces.value = watchfaces.value.filter((w) => w.id !== active.value!.id);
  if (watchfaces.value.length === 0) {
    watchfaces.value = [createDefaultWatchface(t('astrotoo.editor.defaultName'))];
  }
  activeId.value = watchfaces.value[0].id;
  selectedIndex.value = null;
  persist();
  if (hadImage) void pruneStoredImages();
}

async function handleLoadFromDevice() {
  isLoadingFromDevice.value = true;
  try {
    const info = await astrotooGetClockInfo(props.deviceIp, props.device.device_id);
    const items = info.items.map((item, idx) => normalizeAstroTooItem(item, idx));
    const existing = info.clock_id > 0 ? watchfaces.value.find((w) => w.clockId === info.clock_id) : undefined;
    const name = info.clock_name || info.name_en || info.name_cn || `Clock #${info.clock_id}`;
    if (existing) {
      existing.name = name;
      existing.items = items;
      existing.updatedAt = Date.now();
      activeId.value = existing.id;
    } else {
      const wf: SavedAstroTooWatchface = {
        id: createAstroTooId(),
        name,
        clockId: info.clock_id,
        backgroundColor: '#0f1219',
        items,
        updatedAt: Date.now(),
      };
      watchfaces.value.push(wf);
      activeId.value = wf.id;
    }
    selectedIndex.value = null;
    persist();
    ElMessage.success(t('astrotoo.editor.loadedFromDevice', { name }));
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isLoadingFromDevice.value = false;
  }
}

async function handleImportJson() {
  const path = await open({
    multiple: false,
    filters: [{ name: 'JSON', extensions: ['json', 'cfg'] }],
  }).catch(() => null);
  if (!path || Array.isArray(path)) return;
  try {
    const text = await readTextFile(path);
    const wf = importWatchfaceJson(text);
    watchfaces.value.push(wf);
    activeId.value = wf.id;
    selectedIndex.value = null;
    persist();
    ElMessage.success(t('astrotoo.editor.imported', { name: wf.name }));
  } catch (err) {
    ElMessage.error(String(err));
  }
}

async function handleExportJson() {
  if (!active.value) return;
  const path = await save({
    defaultPath: `${active.value.name.replace(/[^\w-]+/g, '_') || 'watchface'}.json`,
    filters: [{ name: 'JSON', extensions: ['json'] }],
  }).catch(() => null);
  if (!path) return;
  try {
    await writeTextFile(path, exportWatchfaceJson(active.value));
    ElMessage.success(t('astrotoo.editor.exported'));
  } catch (err) {
    ElMessage.error(String(err));
  }
}

// Background image controls
async function handlePickBgImage() {
  if (!active.value) return;
  const path = await open({
    multiple: false,
    filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp'] }],
  }).catch(() => null);
  if (!path || Array.isArray(path)) return;
  isLoadingImage.value = true;
  try {
    const img: ScreenImage = await storeLocalImage(path);
    active.value.backgroundImage = img;
    touchActive();
    void pruneStoredImages();
  } catch (err) {
    ElMessage.error(String(err));
  } finally {
    isLoadingImage.value = false;
  }
}

function handleApplyBgUrl() {
  if (!active.value) return;
  const url = imageUrlInput.value.trim();
  if (!url) return;
  active.value.backgroundImage = { type: 'url', source: url };
  imageUrlInput.value = '';
  touchActive();
}

function handleRemoveBgImage() {
  if (!active.value) return;
  delete active.value.backgroundImage;
  touchActive();
  void pruneStoredImages();
}

// Element list controls
function addPreset(preset: AstroTooDispPreset) {
  if (!active.value) return;
  const nextIndex = active.value.items.length;
  const resolvedDisp = preset.autoSlot ? pickNextImageSlotDisp(active.value.items) : preset.disp;
  const isAsset = isAstroTooAssetDisp(resolvedDisp);
  const item = normalizeAstroTooItem(
    {
      item_id: `DispItem_${nextIndex + 1}`,
      disp: resolvedDisp,
      font: isAsset ? 0 : (fontOptions.value[0]?.id ?? 6),
      size: preset.defaultSize,
      x: preset.fullScreen ? 0 : Math.round((ASTROTOO_CANVAS_SIZE - preset.defaultW) / 2),
      y: preset.fullScreen ? 0 : Math.min(ASTROTOO_CANVAS_SIZE - preset.defaultH, 40 + (nextIndex % 6) * 56),
      w: preset.defaultW,
      h: preset.defaultH,
      alig: 3,
      hier: preset.fullScreen ? 0 : nextIndex + 1,
      color_1: '#ffffff',
      color_2: '#000000',
      info: resolvedDisp === 49 ? 'Hello' : '',
    },
    nextIndex,
  );
  if (preset.fullScreen) {
    active.value.items.unshift(item);
    selectedIndex.value = 0;
  } else {
    active.value.items.push(item);
    selectedIndex.value = active.value.items.length - 1;
  }
  addElementOpen.value = false;
  touchActive();
}

function removeItem(idx: number) {
  if (!active.value) return;
  const hadAsset = !!active.value.items[idx]?.localAsset;
  active.value.items.splice(idx, 1);
  if (selectedIndex.value === idx) selectedIndex.value = null;
  else if (selectedIndex.value !== null && selectedIndex.value > idx) selectedIndex.value -= 1;
  touchActive();
  if (hadAsset) void pruneStoredImages();
}

function itemAssetMeta(item: AstroTooClockItem): LoadedAstroTooAsset | null {
  if (!item.localAsset) return null;
  return assetMetaByKey.value[assetCacheKey(item.localAsset)] ?? null;
}

async function ensureAssetMeta(image: ScreenImage | undefined) {
  if (!image) return;
  const key = assetCacheKey(image);
  if (assetMetaByKey.value[key]) return;
  try {
    const loaded = await loadAstroTooAsset(image);
    assetMetaByKey.value = { ...assetMetaByKey.value, [key]: loaded };
  } catch {
    // Ignore preview metadata failure; upload will surface the error if needed.
  }
}

async function handlePickItemAsset(item: AstroTooClockItem) {
  const path = await open({
    multiple: false,
    filters: [
      {
        name: 'Images & Animations',
        extensions: ['gif', 'webp', 'png', 'jpg', 'jpeg', 'bmp', 'divm', 'bin'],
      },
    ],
  }).catch(() => null);
  if (!path || Array.isArray(path)) return;
  isLoadingImage.value = true;
  try {
    const stored = await storeLocalImage(path);
    item.localAsset = stored;
    item.image_addr = stored.name || stored.source;
    await ensureAssetMeta(stored);
    touchActive();
    void pruneStoredImages();
  } catch (err) {
    ElMessage.error(String(err));
  } finally {
    isLoadingImage.value = false;
  }
}

async function handleApplyItemAssetUrl(item: AstroTooClockItem) {
  const url = itemAssetUrlInput.value.trim();
  if (!url) return;
  const img: ScreenImage = { type: 'url', source: url };
  item.localAsset = img;
  item.image_addr = url.split(/[\\/]/).pop() || url;
  itemAssetUrlInput.value = '';
  await ensureAssetMeta(img);
  touchActive();
}

function handleRemoveItemAsset(item: AstroTooClockItem) {
  const hadStored = item.localAsset?.type === 'stored';
  delete item.localAsset;
  item.image_addr = '';
  touchActive();
  if (hadStored) void pruneStoredImages();
}

function fillItemFullScreen(item: AstroTooClockItem) {
  item.x = 0;
  item.y = 0;
  item.w = ASTROTOO_CANVAS_SIZE;
  item.h = ASTROTOO_CANVAS_SIZE;
  touchActive();
}

function matchItemAspect(item: AstroTooClockItem) {
  const meta = itemAssetMeta(item);
  if (!meta || meta.width <= 0 || meta.height <= 0) return;
  const ratio = meta.width / meta.height;
  if (ratio >= 1) {
    item.h = Math.max(16, Math.min(ASTROTOO_CANVAS_SIZE, Math.round(item.w / ratio)));
  } else {
    item.w = Math.max(16, Math.min(ASTROTOO_CANVAS_SIZE, Math.round(item.h * ratio)));
  }
  touchActive();
}

function showAssetSection(item: AstroTooClockItem): boolean {
  return isAstroTooAssetDisp(item.disp) || !!item.localAsset || !!item.image_addr;
}

function assetBadgeText(item: AstroTooClockItem): string {
  const meta = itemAssetMeta(item);
  const name = item.localAsset
    ? (item.localAsset.type === 'stored' ? (item.localAsset.name || item.localAsset.source) : item.localAsset.source.split(/[\\/]/).pop())
    : item.image_addr;
  if (meta && meta.frameCount > 1) return `${name || meta.format.toUpperCase()} · ${meta.frameCount}f`;
  return name || '';
}

function assetNeedsSizeWarning(item: AstroTooClockItem): boolean {
  const meta = itemAssetMeta(item);
  if (!meta) return false;
  return (meta.format === 'webp' || meta.format === 'png') && meta.sizeBytes > 500 * 1024;
}

function updateItemPosition(idx: number, x: number, y: number) {
  const item = active.value?.items[idx];
  if (!item) return;
  item.x = x;
  item.y = y;
  touchActive();
}

function itemLabel(item: AstroTooClockItem): string {
  if (item.disp === 49 && item.info.trim()) return item.info.trim();
  const preset = ASTROTOO_DISP_PRESETS.find((p) => p.disp === item.disp);
  return preset ? t(`astrotoo.disp.${preset.labelKey}`) : `disp #${item.disp}`;
}

function handleKeydown(e: KeyboardEvent) {
  if (!active.value || selectedIndex.value === null) return;
  const item = active.value.items[selectedIndex.value];
  if (!item) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest('input, textarea, select, [contenteditable="true"], .el-select, .el-slider, .el-input-number')) return;

  const step = e.shiftKey ? 8 : 1;
  const moves: Record<string, [number, number]> = {
    ArrowLeft: [-step, 0],
    ArrowRight: [step, 0],
    ArrowUp: [0, -step],
    ArrowDown: [0, step],
  };
  const move = moves[e.key];
  if (move) {
    e.preventDefault();
    item.x += move[0];
    item.y += move[1];
    touchActive();
  } else if (e.key === 'Delete') {
    e.preventDefault();
    removeItem(selectedIndex.value);
  } else if (e.key === 'Escape') {
    selectedIndex.value = null;
  }
}

// Push actions
async function handlePushToDevice() {
  if (!active.value || isPushing.value) return;
  if (active.value.items.length === 0) {
    ElMessage.warning(t('astrotoo.editor.emptyItemsWarning'));
    return;
  }
  isPushing.value = true;
  try {
    const bgDataUrl = await renderAstroTooBackground(active.value.backgroundColor, active.value.backgroundImage);
    const wireItems = toWireAstroTooItems(active.value.items);
    const itemAssets: AstroTooItemAssetUpload[] = [];
    for (let idx = 0; idx < active.value.items.length; idx++) {
      const localAsset = active.value.items[idx].localAsset;
      if (!localAsset) continue;
      const loaded = await loadAstroTooAsset(localAsset);
      itemAssets.push({ item_index: idx, data: loaded.dataUrl });
    }
    if (active.value.clockId <= 0) {
      const createdId = await astrotooCreateWatchface(
        props.deviceIp,
        props.device.device_id,
        active.value.name,
        bgDataUrl,
        wireItems,
        active.value.backgroundColor,
        itemAssets,
      );
      active.value.clockId = createdId;
      touchActive();
      ElMessage.success(t('astrotoo.editor.createdOnDevice', { id: createdId }));
    } else {
      await astrotooPatchWatchface(
        props.deviceIp,
        props.device.device_id,
        active.value.clockId,
        active.value.name,
        bgDataUrl,
        wireItems,
        active.value.backgroundColor,
        itemAssets,
      );
      ElMessage.success(t('astrotoo.editor.appliedToDevice'));
    }
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isPushing.value = false;
  }
}

async function handleShowOnDevice() {
  if (!active.value || active.value.clockId <= 0 || isShowing.value) return;
  isShowing.value = true;
  try {
    await selectClock({
      ipAddress: props.deviceIp,
      deviceId: props.device.device_id,
      deviceType: props.device.device_type,
      clockId: active.value.clockId,
    });
    ElMessage.success(t('astrotoo.switched', { id: active.value.clockId }));
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isShowing.value = false;
  }
}

async function submitShare() {
  if (!active.value || active.value.clockId <= 0 || isUploading.value) return;
  isUploading.value = true;
  try {
    const previewData = await renderAstroTooAppPreview(active.value);
    const result = await astrotooShareWatchface({
      ipAddress: props.deviceIp,
      deviceId: props.device.device_id,
      clockId: active.value.clockId,
      clockName: active.value.name,
      previewData,
      shareToOthers: shareToOthers.value,
      classifyId: shareToOthers.value ? shareClassifyId.value ?? null : null,
      messageInfo: shareMessageInfo.value,
    });
    if (result.shared) {
      shareDialogVisible.value = false;
      ElMessage.success(t('astrotoo.share.success'));
    } else {
      ElMessage.warning(t('astrotoo.share.notConfirmed'));
    }
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isUploading.value = false;
  }
}

onMounted(() => {
  loadForDevice();
  void loadDeviceMeta();
  window.addEventListener('keydown', handleKeydown);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeydown);
});

watch(
  () => props.deviceIp,
  () => {
    loadForDevice();
    void loadDeviceMeta();
  },
);
watch(
  () => active.value?.items.map((it) => it.localAsset ? assetCacheKey(it.localAsset) : '').join('|') ?? '',
  () => {
    for (const item of active.value?.items ?? []) {
      if (item.localAsset) void ensureAssetMeta(item.localAsset);
    }
  },
  { immediate: true },
);
watch(
  () => route.query.watchface,
  (id) => {
    if (typeof id === 'string' && watchfaces.value.some((w) => w.id === id)) {
      activeId.value = id;
      selectedIndex.value = null;
    }
  },
);
</script>

<template>
  <div class="astrotoo-manager">
    <section class="app-card">
      <div class="app-card-header">
        <div>
          <div class="app-card-title">{{ t('astrotoo.editor.savedTitle') }}</div>
          <div class="app-muted hint">{{ t('astrotoo.editor.savedHint') }}</div>
        </div>
        <div class="bar-actions">
          <el-button :icon="Plus" size="small" @click="handleNew">{{ t('astrotoo.editor.new') }}</el-button>
          <el-button :icon="Monitor" size="small" :loading="isLoadingFromDevice" @click="handleLoadFromDevice">
            {{ t('astrotoo.editor.loadFromDevice') }}
          </el-button>
          <el-button :icon="Download" size="small" @click="handleImportJson">{{ t('astrotoo.editor.importJson') }}</el-button>
          <el-button :icon="Upload" size="small" :disabled="!active" @click="handleExportJson">{{ t('astrotoo.editor.exportJson') }}</el-button>
        </div>
      </div>
      <div class="app-card-body">
        <div class="wf-strip">
          <button
            v-for="wf in watchfaces"
            :key="wf.id"
            class="wf-tile"
            :class="{ active: wf.id === active?.id }"
            @click="activeId = wf.id; selectedIndex = null"
          >
            <AstroTooThumb :watchface="wf" :size="52" />
            <span class="wf-tile-text">
              <span class="wf-tile-name">{{ wf.name }}</span>
              <span class="wf-tile-badge app-mono">
                {{ wf.clockId > 0 ? `#${wf.clockId}` : t('astrotoo.editor.draft') }}
              </span>
            </span>
          </button>
        </div>
      </div>
    </section>

    <section v-if="active" class="screen-editor app-card">
      <div class="preview-pane">
        <AstroTooPreview
          :background-color="active.backgroundColor"
          :background-image="active.backgroundImage"
          :items="active.items"
          :selected-index="selectedIndex"
          :scale="320"
          @select-item="selectedIndex = $event"
          @update:item-position="updateItemPosition"
        />
        <span class="app-muted preview-caption">{{ active.name }} · 480 × 480</span>

        <div class="device-actions">
          <el-button type="primary" :icon="Promotion" :loading="isPushing" class="action-main" @click="handlePushToDevice">
            {{ active.clockId > 0 ? t('astrotoo.editor.applyToDevice') : t('astrotoo.editor.createOnDevice') }}
          </el-button>
          <div v-if="active.clockId > 0" class="action-secondary-row">
            <el-button :icon="Monitor" :loading="isShowing" @click="handleShowOnDevice">
              {{ t('astrotoo.editor.showOnDevice') }}
            </el-button>
            <el-tooltip
              :disabled="!!capabilities?.supports_clock_share"
              :content="t('astrotoo.share.unsupported')"
              placement="top"
            >
              <el-button
                :icon="Upload"
                :disabled="!capabilities?.supports_clock_share"
                @click="shareDialogVisible = true"
              >
                {{ t('astrotoo.share.button') }}
              </el-button>
            </el-tooltip>
          </div>
        </div>
      </div>

      <div class="controls-pane">
        <div class="name-row">
          <el-input v-model="active.name" :placeholder="t('astrotoo.editor.namePlaceholder')" maxlength="63" @input="touchActive" />
          <el-tooltip :content="t('astrotoo.editor.duplicate')" placement="top">
            <el-button :icon="CopyDocument" circle @click="handleDuplicate" />
          </el-tooltip>
          <el-tooltip :content="t('astrotoo.editor.delete')" placement="top">
            <el-button :icon="Delete" circle type="danger" plain @click="handleDelete" />
          </el-tooltip>
        </div>

        <div class="section-divider" />

        <div class="bg-header">
          <span class="app-card-title">{{ t('astrotoo.editor.background') }}</span>
          <div class="bg-color-control">
            <span class="app-muted bg-color-label">{{ t('astrotoo.editor.bgColor') }}</span>
            <div class="color-chip">
              <el-color-picker v-model="active.backgroundColor" size="small" @change="touchActive" />
              <span class="color-hex app-mono">{{ (active.backgroundColor || '#0f1219').toUpperCase() }}</span>
            </div>
          </div>
        </div>

        <div v-if="active.backgroundImage" class="current-image">
          <el-icon class="current-icon"><Picture /></el-icon>
          <div class="current-text">
            <div class="current-source">
              {{ active.backgroundImage.type === 'stored' ? (active.backgroundImage.name || active.backgroundImage.source) : active.backgroundImage.source }}
            </div>
          </div>
          <el-button :icon="Delete" text circle type="danger" @click="handleRemoveBgImage" />
        </div>

        <button class="dropzone" :disabled="isLoadingImage" @click="handlePickBgImage">
          <el-icon class="dropzone-icon"><FolderOpened /></el-icon>
          <span class="dropzone-title">{{ t('screenEditor.loadFromComputer') }}</span>
          <span class="app-muted dropzone-hint">PNG, JPG, WebP, BMP · 480×480 JPEG 4:2:0</span>
        </button>

        <div class="url-row">
          <el-input v-model="imageUrlInput" :prefix-icon="Link" :placeholder="t('screenEditor.imageUrl')" clearable
            @keyup.enter="handleApplyBgUrl" />
          <el-button :disabled="!imageUrlInput.trim()" @click="handleApplyBgUrl">{{ t('screenEditor.load') }}</el-button>
        </div>

        <div class="app-muted bg-anim-hint">{{ t('astrotoo.editor.bgStaticHint') }}</div>

        <div class="section-divider" />

        <div class="texts-header">
          <div>
            <div class="app-card-title">
              {{ t('astrotoo.editor.elements') }}
              <span v-if="active.items.length" class="texts-count">{{ active.items.length }}</span>
            </div>
            <div class="app-muted texts-hint">{{ t('astrotoo.editor.elementsHint') }}</div>
          </div>
          <el-popover
            v-model:visible="addElementOpen"
            trigger="click"
            placement="bottom-end"
            :width="300"
            :teleported="true"
            popper-class="astrotoo-preset-popper"
          >
            <template #reference>
              <el-button type="primary" plain :icon="Plus">
                {{ t('astrotoo.editor.addElement') }}
                <el-icon class="el-icon--right"><ArrowDown /></el-icon>
              </el-button>
            </template>
            <div class="preset-popover">
              <div v-for="(groupItems, groupKey) in presetGroups" :key="groupKey" class="preset-group">
                <div class="preset-group-title">{{ t(`astrotoo.dispGroups.${groupKey}`) }}</div>
                <button
                  v-for="preset in groupItems"
                  :key="preset.disp"
                  type="button"
                  class="preset-row"
                  @click="addPreset(preset)"
                >
                  <span class="preset-label">{{ t(`astrotoo.disp.${preset.labelKey}`) }}</span>
                  <span class="preset-sample app-mono">{{ preset.sample }}</span>
                </button>
              </div>
            </div>
          </el-popover>
        </div>

        <div v-if="active.items.length === 0" class="texts-empty app-muted">
          {{ t('astrotoo.editor.noElements') }}
        </div>

        <div v-else class="text-list">
          <div v-for="(item, idx) in active.items" :key="`${item.item_id}-${idx}`" class="text-item"
            :class="{ 'is-active': selectedIndex === idx }">
            <div class="text-row" role="button" tabindex="0"
              @click="selectedIndex = selectedIndex === idx ? null : idx">
              <el-icon v-if="isAstroTooAssetDisp(item.disp) || item.localAsset" class="asset-row-icon"><Picture /></el-icon>
              <span v-else class="swatch" :style="{ background: item.color_1 || '#ffffff' }" />
              <span class="text-label">{{ itemLabel(item) }}</span>
              <span v-if="assetBadgeText(item)" class="asset-row-badge app-mono">{{ assetBadgeText(item) }}</span>
              <span class="app-mono text-pos">{{ item.x }}, {{ item.y }}</span>
              <el-button :icon="Delete" text circle size="small" type="danger" @click.stop="removeItem(idx)" />
              <el-icon class="chevron"><ArrowDown /></el-icon>
            </div>

            <div v-if="selectedIndex === idx" class="item-body">
              <template v-if="isAstroTooAssetDisp(item.disp)">
                <div class="field-grid">
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.dispType') }}</span>
                    <el-input-number v-model="item.disp" :min="0" :max="999" size="small" @change="touchActive" />
                  </label>
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.layer') }}</span>
                    <el-input-number v-model="item.hier" :min="-100" :max="100" size="small" @change="touchActive" />
                  </label>
                </div>

                <div v-if="showAssetSection(item)" class="asset-panel">
                  <div v-if="item.localAsset" class="current-image">
                    <el-icon class="current-icon"><Picture /></el-icon>
                    <div class="current-text">
                      <div class="current-source">
                        {{ item.localAsset.type === 'stored' ? (item.localAsset.name || item.localAsset.source) : item.localAsset.source }}
                      </div>
                      <div v-if="itemAssetMeta(item)" class="app-muted asset-meta-line app-mono">
                        {{ itemAssetMeta(item)!.format.toUpperCase() }}
                        · {{ itemAssetMeta(item)!.width }}×{{ itemAssetMeta(item)!.height }}
                        <template v-if="itemAssetMeta(item)!.frameCount > 1">
                          · {{ t('astrotoo.editor.assetFrames', { count: itemAssetMeta(item)!.frameCount }) }}
                        </template>
                        · {{ formatAssetSize(itemAssetMeta(item)!.sizeBytes) }}
                      </div>
                    </div>
                    <el-button :icon="Delete" text circle type="danger" @click="handleRemoveItemAsset(item)" />
                  </div>

                  <div v-if="assetNeedsSizeWarning(item)" class="asset-warn">
                    {{ t('astrotoo.editor.assetSizeWarning') }}
                  </div>

                  <button class="dropzone asset-dropzone" :disabled="isLoadingImage" @click="handlePickItemAsset(item)">
                    <el-icon class="dropzone-icon"><FolderOpened /></el-icon>
                    <span class="dropzone-title">{{ t('astrotoo.editor.assetChoose') }}</span>
                    <span class="app-muted dropzone-hint">{{ t('astrotoo.editor.assetFormats') }}</span>
                  </button>

                  <div class="url-row">
                    <el-input
                      v-model="itemAssetUrlInput"
                      :prefix-icon="Link"
                      :placeholder="t('screenEditor.imageUrl')"
                      size="small"
                      clearable
                      @keyup.enter="handleApplyItemAssetUrl(item)"
                    />
                    <el-button size="small" :disabled="!itemAssetUrlInput.trim()" @click="handleApplyItemAssetUrl(item)">
                      {{ t('screenEditor.load') }}
                    </el-button>
                  </div>

                  <div class="asset-quick-row">
                    <el-button size="small" @click="fillItemFullScreen(item)">
                      {{ t('astrotoo.editor.fillCanvas') }}
                    </el-button>
                    <el-button size="small" :disabled="!itemAssetMeta(item)" @click="matchItemAspect(item)">
                      {{ t('astrotoo.editor.matchAspect') }}
                    </el-button>
                  </div>
                </div>

                <div class="field-grid">
                  <div class="field">
                    <div class="field-label-row">
                      <span class="field-label">{{ t('astrotoo.editor.opacity') }}</span>
                      <span class="field-value app-mono">{{ item.transp }}%</span>
                    </div>
                    <div class="slider-wrap">
                      <el-slider v-model="item.transp" :min="0" :max="100" @change="touchActive" />
                    </div>
                  </div>
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.angle') }}</span>
                    <el-input-number v-model="item.angle" :min="-360" :max="360" size="small" @change="touchActive" />
                  </label>
                </div>
              </template>

              <template v-else>
                <div class="field-grid">
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.dispType') }}</span>
                    <el-input-number v-model="item.disp" :min="0" :max="999" size="small" @change="touchActive" />
                  </label>
                  <div class="field">
                    <span class="field-label">{{ t('astrotoo.editor.font') }}</span>
                    <el-select
                      v-model="item.font"
                      size="small"
                      filterable
                      fit-input-width
                      placement="bottom-start"
                      @change="touchActive"
                    >
                      <el-option v-for="f in fontOptions" :key="f.id" :label="f.label" :value="f.id">
                        <span :title="f.label">{{ f.label }}</span>
                      </el-option>
                    </el-select>
                  </div>
                </div>

                <label v-if="item.disp === 49" class="field">
                  <span class="field-label">{{ t('astrotoo.editor.customText') }}</span>
                  <el-input v-model="item.info" size="small" @input="touchActive" />
                </label>

                <div class="field-grid">
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.size') }}</span>
                    <el-input-number v-model="item.size" :min="12" :max="240" size="small" @change="touchActive" />
                  </label>
                  <label class="field">
                    <span class="field-label">{{ t('astrotoo.editor.alignment') }}</span>
                    <el-segmented
                      v-model="item.alig"
                      size="small"
                      :options="ASTROTOO_ALIGN_OPTIONS.map((o) => ({ label: t(`textElement.${o.labelKey}`), value: o.value }))"
                      @change="touchActive"
                    />
                  </label>
                </div>

                <div class="field-grid">
                  <div class="field">
                    <div class="field-label-row">
                      <span class="field-label">{{ t('astrotoo.editor.opacity') }}</span>
                      <span class="field-value app-mono">{{ item.transp }}%</span>
                    </div>
                    <div class="slider-wrap">
                      <el-slider v-model="item.transp" :min="0" :max="100" @change="touchActive" />
                    </div>
                  </div>
                  <div class="color-pair">
                    <div class="field">
                      <span class="field-label">{{ t('astrotoo.editor.color1') }}</span>
                      <div class="color-chip">
                        <el-color-picker v-model="item.color_1" size="small" @change="touchActive" />
                        <span class="color-hex app-mono">{{ (item.color_1 || '#ffffff').toUpperCase() }}</span>
                      </div>
                    </div>
                    <div class="field">
                      <span class="field-label">{{ t('astrotoo.editor.color2') }}</span>
                      <div class="color-chip">
                        <el-color-picker v-model="item.color_2" size="small" @change="touchActive" />
                        <span class="color-hex app-mono">{{ (item.color_2 || '#000000').toUpperCase() }}</span>
                      </div>
                    </div>
                  </div>
                </div>
              </template>

              <div class="rect-grid">
                <label class="field">
                  <span class="field-label">X</span>
                  <el-input-number v-model="item.x" size="small" :controls="false" @change="touchActive" />
                </label>
                <label class="field">
                  <span class="field-label">Y</span>
                  <el-input-number v-model="item.y" size="small" :controls="false" @change="touchActive" />
                </label>
                <label class="field">
                  <span class="field-label">W</span>
                  <el-input-number v-model="item.w" :min="16" :max="480" size="small" :controls="false" @change="touchActive" />
                </label>
                <label class="field">
                  <span class="field-label">H</span>
                  <el-input-number v-model="item.h" :min="16" :max="480" size="small" :controls="false" @change="touchActive" />
                </label>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <el-dialog v-model="shareDialogVisible" :title="t('astrotoo.share.title')" width="460px" align-center>
      <p class="app-muted share-desc">{{ t('astrotoo.share.desc') }}</p>
      <el-form label-position="top">
        <el-form-item :label="t('astrotoo.share.publicLabel')">
          <el-switch v-model="shareToOthers" />
        </el-form-item>
        <el-form-item v-if="shareToOthers" :label="t('astrotoo.share.classifyId')">
          <el-input-number v-model="shareClassifyId" :min="1" :controls="false" style="width: 100%" />
        </el-form-item>
        <el-form-item :label="t('astrotoo.share.notes')">
          <el-input v-model="shareMessageInfo" type="textarea" :rows="3" maxlength="500" show-word-limit />
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="shareDialogVisible = false">{{ t('common.cancel') }}</el-button>
        <el-button type="primary" :loading="isUploading" @click="submitShare">{{ t('astrotoo.share.submit') }}</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.astrotoo-manager {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.hint {
  font-size: 13px;
  margin-top: 2px;
}

.bar-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.bar-actions .el-button + .el-button {
  margin-left: 0;
}

.wf-strip {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.wf-tile {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  padding: 6px 12px 6px 6px;
  border: 1px solid var(--el-border-color);
  border-radius: 12px;
  background: var(--el-fill-color-lighter);
  color: var(--el-text-color-regular);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s, color 0.15s;
}

.wf-tile:hover {
  border-color: var(--el-color-primary-light-5);
}

.wf-tile.active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
}

.wf-tile-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  max-width: 150px;
}

.wf-tile-name {
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.wf-tile-badge {
  font-size: 11px;
  color: var(--el-text-color-secondary);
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
  gap: 14px;
  padding: 6px;
}

.preview-caption {
  font-size: 12.5px;
}

.device-actions {
  width: 320px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.action-main {
  width: 100%;
}

.action-secondary-row {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.action-secondary-row .el-button + .el-button {
  margin-left: 0;
}

.controls-pane {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.name-row {
  display: flex;
  gap: 8px;
  align-items: center;
}

.section-divider {
  height: 1px;
  margin: 4px 0;
  background: var(--el-border-color-lighter);
}

.bg-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.bg-color-control {
  display: flex;
  align-items: center;
  gap: 8px;
}

.bg-color-label {
  font-size: 12.5px;
}

.current-image {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 8px 8px 12px;
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
}

.current-icon {
  font-size: 18px;
  color: var(--el-color-primary);
}

.current-text {
  flex: 1;
  min-width: 0;
}

.current-source {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 500;
}

.dropzone {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 18px 16px;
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

.dropzone-icon {
  font-size: 22px;
  color: var(--el-color-primary);
}

.dropzone-title {
  font-weight: 600;
  font-size: 13.5px;
}

.dropzone-hint {
  font-size: 11.5px;
}

.url-row {
  display: flex;
  gap: 8px;
}

.bg-anim-hint {
  font-size: 12px;
  line-height: 1.4;
}

.asset-row-icon {
  font-size: 15px;
  color: var(--el-color-primary);
  flex-shrink: 0;
}

.asset-row-badge {
  max-width: 140px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: var(--el-text-color-secondary);
  background: var(--el-fill-color);
  padding: 1px 6px;
  border-radius: 6px;
}

.asset-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.asset-meta-line {
  font-size: 11px;
  margin-top: 2px;
}

.asset-warn {
  font-size: 12px;
  color: var(--el-color-warning);
  padding: 6px 10px;
  border-radius: var(--app-radius-sm);
  background: var(--el-color-warning-light-9);
}

.asset-dropzone {
  padding: 12px 14px;
}

.asset-quick-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.asset-quick-row .el-button + .el-button {
  margin-left: 0;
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
  padding: 18px;
  text-align: center;
  border: 1px dashed var(--el-border-color);
  border-radius: var(--app-radius-sm);
  font-size: 13px;
}

.text-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.text-item {
  border: 1px solid var(--el-border-color-light);
  border-radius: var(--app-radius-sm);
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
}

.text-row:hover {
  background: var(--el-fill-color-light);
}

.swatch {
  width: 14px;
  height: 14px;
  border-radius: 4px;
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.25);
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

.item-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 12px;
  border-top: 1px solid var(--el-border-color-lighter);
}

.field-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px 16px;
  align-items: start;
}

.rect-grid {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.field :deep(.el-input-number),
.field :deep(.el-select),
.field :deep(.el-segmented) {
  width: 100%;
}

.field-label-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.field-label {
  font-size: 12px;
  line-height: 1.3;
  color: var(--el-text-color-secondary);
}

.field-value {
  font-size: 12px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--el-text-color-primary);
}

.slider-wrap {
  height: 32px;
  display: flex;
  align-items: center;
  padding: 0 9px;
}

.slider-wrap :deep(.el-slider) {
  width: 100%;
}

.color-pair {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
  align-items: start;
}

.color-chip {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 32px;
  padding: 0 10px 0 4px;
  border: 1px solid var(--el-border-color);
  border-radius: var(--app-radius-sm);
  background: var(--el-bg-color);
  transition: border-color 0.15s;
}

.color-chip:hover {
  border-color: var(--el-border-color-hover, var(--el-color-primary-light-5));
}

.color-pair .color-chip {
  width: 100%;
}

.color-chip :deep(.el-color-picker) {
  height: 22px;
  line-height: 1;
}

.color-chip :deep(.el-color-picker__trigger) {
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: 5px;
  background: transparent;
}

.color-chip :deep(.el-color-picker__color) {
  border: none;
  border-radius: 5px;
  overflow: hidden;
  box-shadow: inset 0 0 0 1px rgba(15, 23, 42, 0.22);
}

:global(html.dark) .color-chip :deep(.el-color-picker__color) {
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.22);
}

.color-chip :deep(.el-color-picker__icon) {
  display: none;
}

.color-hex {
  font-size: 12px;
  color: var(--el-text-color-regular);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.preset-popover {
  max-height: 300px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-right: 2px;
}

.preset-group {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.preset-group-title {
  padding: 4px 8px 2px;
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--el-text-color-secondary);
}

.preset-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  padding: 7px 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--el-text-color-primary);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  transition: background-color 0.12s, color 0.12s;
}

.preset-row:hover {
  background: var(--app-hover);
  color: var(--el-color-primary);
}

.preset-sample {
  font-size: 11.5px;
  color: var(--el-text-color-secondary);
}

.share-desc {
  margin: 0 0 14px;
  font-size: 13px;
}

@media (max-width: 980px) {
  .screen-editor {
    grid-template-columns: 1fr;
  }
}
</style>
