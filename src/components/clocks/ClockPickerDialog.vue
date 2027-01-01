<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { Check, Search } from '@element-plus/icons-vue';

import ClockPreviewImage from './ClockPreviewImage.vue';
import AstroTooThumb from '../astrotoo/AstroTooThumb.vue';
import { astrotooGetDeviceClocks } from '../../api/astrotoo';
import { getStoreCategories, getStoreClocks } from '../../api/clockStore';
import {
  resolveClockPreview,
  seedClockPreviews,
  setClockPreview,
} from '../../composables/useClockConfigCache';
import { isAstroToo } from '../../composables/useDevices';
import { loadAstroTooWatchfaces } from '../../utils/astrotooStorage';
import type { DivoomDevice } from '../../types/device';
import type { AstroTooDeviceClock, SavedAstroTooWatchface } from '../../types/astrotoo';
import type { StoreCategory, StoreClock } from '../../types/clockStore';

const PAGE_SIZE = 48;
const MY_TAB = -1;
const CLASSIC_CATEGORY_ID = 4;
const LOOP_PLAYLIST_CATEGORY_ID = 26;

const categoriesCache = new Map<string, StoreCategory[]>();

const props = defineProps<{
  modelValue: boolean;
  device: DivoomDevice;
  deviceIp: string;
  selectedClockId: number;
  excludeClockIds?: number[];
}>();

const emit = defineEmits<{
  'update:modelValue': [value: boolean];
  select: [payload: { clockId: number; name: string; previewUrl: string }];
}>();

const { t, locale } = useI18n();

const isAstro = computed(() => isAstroToo(props.device));
const cloudFamily = computed(() => (isAstro.value ? 'AstroToo' : 'LCD'));

const categories = ref<StoreCategory[]>([]);
const selectedCategory = ref<number>(CLASSIC_CATEGORY_ID);
const storeClocks = ref<StoreClock[]>([]);
const localWatchfaces = ref<SavedAstroTooWatchface[]>([]);
const cloudClocks = ref<AstroTooDeviceClock[]>([]);

const searchQuery = ref('');
const hasMore = ref(false);
const pageStart = ref(1);
const isLoadingCategories = ref(false);
const isLoadingClocks = ref(false);
const isLoadingMore = ref(false);
const storeError = ref('');

const manualClockId = ref<number | undefined>(undefined);
const isApplyingManual = ref(false);

const storeLanguage = computed(() => (locale.value.toLowerCase().startsWith('zh') ? 'zh-hans' : 'en'));
const excludedSet = computed(() => new Set((props.excludeClockIds ?? []).filter((id) => id > 0)));

const localWithId = computed(() =>
  localWatchfaces.value.filter((w) => w.clockId > 0 && !excludedSet.value.has(w.clockId)),
);

const filteredLocalClocks = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return localWithId.value;
  return localWithId.value.filter(
    (w) => w.name.toLowerCase().includes(q) || String(w.clockId).includes(q),
  );
});

const filteredCloudClocks = computed(() => {
  const localIds = new Set(localWithId.value.map((w) => w.clockId));
  const q = searchQuery.value.trim().toLowerCase();
  return cloudClocks.value.filter(
    (c) =>
      !excludedSet.value.has(c.clock_id) &&
      !localIds.has(c.clock_id) &&
      (!q || c.name.toLowerCase().includes(q) || String(c.clock_id).includes(q)),
  );
});

const filteredStoreClocks = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return storeClocks.value.filter(
    (c) =>
      !excludedSet.value.has(c.clock_id) &&
      (!q || c.name.toLowerCase().includes(q) || String(c.clock_id).includes(q)),
  );
});

function reloadLocal() {
  if (!isAstro.value) {
    localWatchfaces.value = [];
    return;
  }
  localWatchfaces.value = loadAstroTooWatchfaces(props.deviceIp);
}

async function loadCloudClocks() {
  if (!isAstro.value || !props.device.device_id) {
    cloudClocks.value = [];
    return;
  }
  try {
    cloudClocks.value = await astrotooGetDeviceClocks(props.device.device_id);
  } catch (err) {
    console.warn('[ClockPicker] Failed to load device clocks:', err);
  }
}

async function loadStoreCategory(classifyId: number, reset = true) {
  if (classifyId === MY_TAB) return;
  if (reset) {
    isLoadingClocks.value = true;
    storeError.value = '';
    pageStart.value = 1;
  } else {
    isLoadingMore.value = true;
  }
  try {
    const start = reset ? 1 : pageStart.value;
    const end = start + PAGE_SIZE - 1;
    const rows = await getStoreClocks(
      props.device.device_id,
      props.device.device_type,
      classifyId,
      start,
      end,
      storeLanguage.value,
    );
    if (selectedCategory.value !== classifyId) return;
    if (reset) {
      storeClocks.value = rows;
    } else {
      const seen = new Set(storeClocks.value.map((r) => r.clock_id));
      storeClocks.value = [...storeClocks.value, ...rows.filter((r) => !seen.has(r.clock_id))];
    }
    pageStart.value = start + rows.length;
    hasMore.value = rows.length >= PAGE_SIZE;
    seedClockPreviews(props.device.device_type, rows);
  } catch (err) {
    if (selectedCategory.value === classifyId) {
      storeError.value = String(err);
      if (reset) storeClocks.value = [];
    }
  } finally {
    isLoadingClocks.value = false;
    isLoadingMore.value = false;
  }
}

async function loadCatalogue() {
  const key = `${cloudFamily.value}:${props.device.device_id ?? 0}:${storeLanguage.value}`;
  const cached = categoriesCache.get(key);
  if (cached && cached.length > 0) {
    categories.value = cached;
    if (selectedCategory.value === MY_TAB || !cached.some((c) => c.classify_id === selectedCategory.value)) {
      const classic = cached.find((c) => c.classify_id === CLASSIC_CATEGORY_ID);
      selectedCategory.value = classic?.classify_id ?? cached[0].classify_id;
    }
    await loadStoreCategory(selectedCategory.value, true);
    return;
  }

  isLoadingCategories.value = true;
  storeError.value = '';
  try {
    const list = await getStoreCategories(
      props.device.device_id,
      props.device.device_type,
      storeLanguage.value,
    );
    const filtered = list.filter((c) => c.classify_id !== LOOP_PLAYLIST_CATEGORY_ID);
    const sorted = [...filtered].sort((a, b) => {
      if (a.classify_id === CLASSIC_CATEGORY_ID) return -1;
      if (b.classify_id === CLASSIC_CATEGORY_ID) return 1;
      return 0;
    });
    categories.value = sorted;
    categoriesCache.set(key, sorted);

    if (sorted.length > 0) {
      const classic = sorted.find((c) => c.classify_id === CLASSIC_CATEGORY_ID);
      const firstNonAlbum = sorted.find((c) => c.classify_id !== 100) ?? sorted[0];
      selectedCategory.value = classic?.classify_id ?? firstNonAlbum.classify_id;
      await loadStoreCategory(selectedCategory.value, true);
    } else if (isAstro.value) {
      selectedCategory.value = MY_TAB;
    }
  } catch (err) {
    storeError.value = String(err);
    if (isAstro.value) selectedCategory.value = MY_TAB;
  } finally {
    isLoadingCategories.value = false;
  }
}

function selectCategory(id: number) {
  if (selectedCategory.value === id) return;
  selectedCategory.value = id;
  searchQuery.value = '';
  storeError.value = '';
  if (id !== MY_TAB) {
    void loadStoreCategory(id, true);
  }
}

function pickStoreClock(clock: StoreClock) {
  const previewUrl = clock.preview_url || clock.device_image_url || '';
  if (previewUrl) {
    setClockPreview(props.device.device_type, clock.clock_id, clock.name, previewUrl);
  }
  emit('select', { clockId: clock.clock_id, name: clock.name, previewUrl });
  emit('update:modelValue', false);
}

function pickLocalWatchface(wf: SavedAstroTooWatchface) {
  emit('select', { clockId: wf.clockId, name: wf.name, previewUrl: '' });
  emit('update:modelValue', false);
}

function pickCloudClock(clock: AstroTooDeviceClock) {
  emit('select', { clockId: clock.clock_id, name: clock.name, previewUrl: '' });
  emit('update:modelValue', false);
}

async function applyManualId() {
  const id = manualClockId.value;
  if (!id || id <= 0 || isApplyingManual.value) return;
  isApplyingManual.value = true;
  try {
    const meta = await resolveClockPreview(
      props.device.device_type,
      props.device.device_id,
      Math.trunc(id),
    );
    emit('select', {
      clockId: Math.trunc(id),
      name: meta?.name ?? '',
      previewUrl: meta?.previewUrl ?? '',
    });
    emit('update:modelValue', false);
  } finally {
    isApplyingManual.value = false;
  }
}

watch(
  () => props.modelValue,
  (open) => {
    if (!open) return;
    searchQuery.value = '';
    manualClockId.value = undefined;
    reloadLocal();
    void loadCloudClocks();
    void loadCatalogue();
  },
  { immediate: true },
);
</script>

<template>
  <el-dialog
    :model-value="modelValue"
    width="min(820px, 92vw)"
    align-center
    append-to-body
    class="clock-picker-dialog"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <div class="picker-header">
        <span class="picker-title">{{ t('clockConfig.pickerTitle') }}</span>
        <el-input
          v-model="searchQuery"
          :prefix-icon="Search"
          :placeholder="t('clockGallery.searchPlaceholder')"
          clearable
          size="small"
          class="picker-search"
        />
      </div>
    </template>

    <div class="picker-body">
      <el-tabs
        :model-value="String(selectedCategory)"
        class="picker-tabs"
        @tab-change="(name) => selectCategory(Number(name))"
      >
        <el-tab-pane v-if="isAstro" :name="String(MY_TAB)">
          <template #label>
            <span class="tab-label">
              <span>{{ t('clockGallery.myTab') }}</span>
              <span v-if="localWithId.length + filteredCloudClocks.length" class="cat-count">
                {{ localWithId.length + filteredCloudClocks.length }}
              </span>
            </span>
          </template>
        </el-tab-pane>
        <el-tab-pane
          v-for="cat in categories"
          :key="cat.classify_id"
          :name="String(cat.classify_id)"
          :label="cat.name"
        />
      </el-tabs>

      <el-alert
        v-if="storeError && selectedCategory !== MY_TAB"
        :title="t('clockGallery.loadError')"
        :description="storeError"
        type="warning"
        :closable="false"
        show-icon
      >
        <el-button size="small" @click="loadCatalogue">{{ t('common.retry') }}</el-button>
      </el-alert>

      <div v-loading="isLoadingCategories || isLoadingClocks" class="picker-scroll">
        <template v-if="isAstro && selectedCategory === MY_TAB">
          <div
            v-if="filteredLocalClocks.length === 0 && filteredCloudClocks.length === 0"
            class="picker-empty app-muted"
          >
            {{ t('clockGallery.myEmpty') }}
          </div>
          <div v-else class="picker-grid">
            <div
              v-for="wf in filteredLocalClocks"
              :key="wf.id"
              class="picker-card"
              :class="{ 'is-selected': wf.clockId === selectedClockId }"
              role="button"
              tabindex="0"
              @click="pickLocalWatchface(wf)"
            >
              <div class="picker-thumb">
                <AstroTooThumb :watchface="wf" :size="112" class="picker-thumb-canvas" />
                <span v-if="wf.clockId === selectedClockId" class="picker-check">
                  <el-icon><Check /></el-icon>
                </span>
              </div>
              <div class="picker-name" :title="wf.name">{{ wf.name }}</div>
              <div class="picker-id app-mono app-muted">#{{ wf.clockId }}</div>
            </div>

            <div
              v-for="clock in filteredCloudClocks"
              :key="clock.clock_id"
              class="picker-card"
              :class="{ 'is-selected': clock.clock_id === selectedClockId }"
              role="button"
              tabindex="0"
              @click="pickCloudClock(clock)"
            >
              <div class="picker-thumb picker-thumb-placeholder">
                <span class="picker-placeholder-text app-mono">#{{ clock.clock_id }}</span>
                <span v-if="clock.clock_id === selectedClockId" class="picker-check">
                  <el-icon><Check /></el-icon>
                </span>
              </div>
              <div class="picker-name" :title="clock.name">{{ clock.name || `#${clock.clock_id}` }}</div>
              <div class="picker-id app-mono app-muted">#{{ clock.clock_id }}</div>
            </div>
          </div>
        </template>

        <template v-else>
          <div
            v-if="!isLoadingCategories && !isLoadingClocks && filteredStoreClocks.length === 0 && !storeError"
            class="picker-empty app-muted"
          >
            {{ t('clockGallery.empty') }}
          </div>
          <div v-else class="picker-grid">
            <div
              v-for="clock in filteredStoreClocks"
              :key="clock.clock_id"
              class="picker-card"
              :class="{ 'is-selected': clock.clock_id === selectedClockId }"
              role="button"
              tabindex="0"
              @click="pickStoreClock(clock)"
            >
              <div class="picker-thumb">
                <ClockPreviewImage
                  :src="clock.preview_url || clock.device_image_url"
                  :alt="clock.name"
                  :fallback-label="`#${clock.clock_id}`"
                />
                <span v-if="clock.clock_id === selectedClockId" class="picker-check">
                  <el-icon><Check /></el-icon>
                </span>
              </div>
              <div class="picker-name" :title="clock.name">{{ clock.name || `#${clock.clock_id}` }}</div>
              <div class="picker-id app-mono app-muted">#{{ clock.clock_id }}</div>
            </div>
          </div>

          <div v-if="hasMore && !searchQuery.trim()" class="load-more-wrap">
            <el-button :loading="isLoadingMore" @click="loadStoreCategory(selectedCategory, false)">
              {{ t('clockGallery.loadMore') }}
            </el-button>
          </div>
        </template>
      </div>
    </div>

    <template #footer>
      <div class="picker-footer">
        <div class="manual-id-row">
          <span class="manual-id-label app-muted">{{ t('clockConfig.byIdManual') }}</span>
          <el-input-number
            v-model="manualClockId"
            :min="1"
            :controls="false"
            size="small"
            class="manual-id-input"
            :placeholder="t('clockGallery.clockIdPlaceholder')"
            @keyup.enter="applyManualId"
          />
          <el-button
            size="small"
            :loading="isApplyingManual"
            :disabled="!manualClockId"
            @click="applyManualId"
          >
            {{ t('clockConfig.applyId') }}
          </el-button>
        </div>
        <el-button @click="emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
      </div>
    </template>
  </el-dialog>
</template>

<style scoped>
.picker-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-right: 28px;
  flex-wrap: wrap;
}

.picker-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--el-text-color-primary);
}

.picker-search {
  width: 220px;
}

.picker-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.picker-tabs :deep(.el-tabs__header) {
  margin-bottom: 0;
}

.picker-tabs :deep(.el-tabs__content) {
  display: none;
}

.tab-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.cat-count {
  padding: 0 6px;
  border-radius: 999px;
  background: var(--el-fill-color);
  color: var(--el-text-color-secondary);
  font-size: 11px;
  line-height: 1.5;
}

.picker-scroll {
  max-height: 56vh;
  min-height: 180px;
  overflow-y: auto;
  padding: 2px;
}

.picker-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(118px, 1fr));
  gap: 10px;
}

.picker-card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 6px;
  border: 1px solid var(--el-border-color-light);
  border-radius: 10px;
  background: var(--el-fill-color-lighter);
  cursor: pointer;
  transition: border-color 0.15s, transform 0.15s, box-shadow 0.15s;
}

.picker-card:hover {
  border-color: var(--el-color-primary-light-5);
  transform: translateY(-1px);
  box-shadow: 0 4px 12px rgba(16, 24, 40, 0.08);
}

.picker-card.is-selected {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.picker-thumb {
  position: relative;
  width: 100%;
  aspect-ratio: 1;
  border-radius: 8px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  display: flex;
  align-items: center;
  justify-content: center;
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.06);
}

.picker-thumb-canvas {
  display: block;
  width: 100% !important;
  height: 100% !important;
  object-fit: cover;
  border-radius: 0 !important;
}

.picker-thumb-placeholder {
  background-image: radial-gradient(rgba(255, 255, 255, 0.1) 1px, transparent 1.2px);
  background-size: 8px 8px;
}

.picker-placeholder-text {
  font-size: 12px;
  color: rgba(255, 255, 255, 0.65);
}

.picker-check {
  position: absolute;
  top: 5px;
  left: 5px;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  background: var(--el-color-primary);
  color: #fff;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 11px;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.35);
}

.picker-name {
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--el-text-color-primary);
}

.picker-id {
  font-size: 11px;
  line-height: 1.2;
}

.picker-empty {
  text-align: center;
  padding: 40px 16px;
  font-size: 13px;
}

.load-more-wrap {
  display: flex;
  justify-content: center;
  margin-top: 14px;
}

.picker-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.manual-id-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.manual-id-label {
  font-size: 12.5px;
}

.manual-id-input {
  width: 116px;
}
</style>
