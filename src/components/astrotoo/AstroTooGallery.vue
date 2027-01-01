<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Check, Edit, Refresh, Search, Key, Setting } from '@element-plus/icons-vue';

import AstroTooThumb from './AstroTooThumb.vue';
import AstroTooClockConfigDrawer from './AstroTooClockConfigDrawer.vue';
import {
  astrotooGetDeviceClocks,
  astrotooGetStoreCategories,
  astrotooGetStoreClockDetail,
  astrotooGetStoreClocks,
  astrotooSelectClock,
} from '../../api/astrotoo';
import {
  clearClockConfigCache,
  hasClockConfig,
  prefetchClockConfigs,
  seedClockPreviews,
} from '../../composables/useAstroTooConfigCache';
import { reportWriteFailure } from '../../composables/useDeviceStatus';
import {
  createAstroTooId,
  loadAstroTooWatchfaces,
  normalizeAstroTooItem,
  saveAstroTooWatchfaces,
} from '../../utils/astrotooStorage';
import type { DivoomDevice } from '../../types/device';
import type {
  AstroTooDeviceClock,
  AstroTooStoreCategory,
  AstroTooStoreClock,
  SavedAstroTooWatchface,
} from '../../types/astrotoo';

const PAGE_SIZE = 48;
const MY_TAB = -1;
const CLASSIC_CATEGORY_ID = 4;

const props = defineProps<{
  device: DivoomDevice;
  deviceIp: string;
  activeClockId: number;
}>();

const emit = defineEmits<{
  selected: [clockId: number];
}>();

const { t, locale } = useI18n();
const router = useRouter();

const categories = ref<AstroTooStoreCategory[]>([]);
const selectedCategory = ref<number>(MY_TAB);
const storeClocks = ref<AstroTooStoreClock[]>([]);
const localWatchfaces = ref<SavedAstroTooWatchface[]>([]);
const cloudClocks = ref<AstroTooDeviceClock[]>([]);

const searchQuery = ref('');
const hasMore = ref(false);
const pageStart = ref(1);
const isLoadingCategories = ref(false);
const isLoadingClocks = ref(false);
const isLoadingMore = ref(false);
const storeError = ref('');

const switchingId = ref<number | null>(null);
const importingId = ref<number | null>(null);

const byIdOpen = ref(false);
const manualClockId = ref<number | undefined>(undefined);

const configTarget = ref<{ clockId: number; name: string; previewUrl: string } | null>(null);
const configDrawerOpen = ref(false);
let checkGen = 0;

function openClockConfig(clockId: number, name: string, previewUrl = '') {
  configTarget.value = { clockId, name, previewUrl };
  configDrawerOpen.value = true;
}

function clockHasConfig(clockId: number): boolean {
  return hasClockConfig(props.device.device_id, clockId, storeLanguage.value);
}

function checkVisibleConfigs(clockIds: number[]) {
  const gen = ++checkGen;
  void prefetchClockConfigs(
    props.device.device_id,
    clockIds,
    storeLanguage.value,
    () => gen === checkGen,
  );
}

const storeLanguage = computed(() => (locale.value.toLowerCase().startsWith('zh') ? 'zh-hans' : 'en'));
const localWithId = computed(() => localWatchfaces.value.filter((w) => w.clockId > 0));
const myCount = computed(() => localWithId.value.length + cloudClocks.value.length);

const filteredStoreClocks = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return storeClocks.value;
  return storeClocks.value.filter(
    (c) => c.name.toLowerCase().includes(q) || String(c.clock_id).includes(q),
  );
});

const filteredLocalClocks = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return localWatchfaces.value;
  return localWatchfaces.value.filter(
    (w) => w.name.toLowerCase().includes(q) || (w.clockId > 0 && String(w.clockId).includes(q)),
  );
});

const filteredCloudClocks = computed(() => {
  const localIds = new Set(localWithId.value.map((w) => w.clockId));
  const q = searchQuery.value.trim().toLowerCase();
  return cloudClocks.value.filter(
    (c) =>
      !localIds.has(c.clock_id) &&
      (!q || c.name.toLowerCase().includes(q) || String(c.clock_id).includes(q)),
  );
});

function statusLabel(status: number | null): string {
  switch (status) {
    case 0:
      return t('astrotoo.status.private');
    case 1:
      return t('astrotoo.status.awaitingYou');
    case 2:
      return t('astrotoo.status.pendingReview');
    case 3:
      return t('astrotoo.status.published');
    case 4:
      return t('astrotoo.status.rejected');
    default:
      return t('astrotoo.status.unknown');
  }
}

function statusTagType(status: number | null): 'info' | 'warning' | 'success' | 'danger' {
  switch (status) {
    case 1:
    case 2:
      return 'warning';
    case 3:
      return 'success';
    case 4:
      return 'danger';
    default:
      return 'info';
  }
}

function reloadLocal() {
  localWatchfaces.value = loadAstroTooWatchfaces(props.deviceIp);
}

async function loadCloudClocks() {
  if (!props.device.device_id) {
    cloudClocks.value = [];
    return;
  }
  try {
    cloudClocks.value = await astrotooGetDeviceClocks(props.device.device_id);
    if (selectedCategory.value === MY_TAB) {
      checkVisibleConfigs(cloudClocks.value.map((c) => c.clock_id));
    }
  } catch (err) {
    console.warn('[AstroToo] Failed to load device clocks:', err);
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
    const rows = await astrotooGetStoreClocks(
      props.device.device_id,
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
    seedClockPreviews(rows);
    checkVisibleConfigs(rows.map((r) => r.clock_id));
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

async function loadCatalogue(initial = false) {
  isLoadingCategories.value = true;
  storeError.value = '';
  try {
    const list = await astrotooGetStoreCategories(props.device.device_id, storeLanguage.value);
    const sorted = [...list].sort((a, b) => {
      if (a.classify_id === CLASSIC_CATEGORY_ID) return -1;
      if (b.classify_id === CLASSIC_CATEGORY_ID) return 1;
      return 0;
    });
    categories.value = sorted;

    if (initial) {
      const classic = sorted.find((c) => c.classify_id === CLASSIC_CATEGORY_ID);
      const firstNonAlbum = sorted.find((c) => c.classify_id !== 100) ?? sorted[0];
      if (myCount.value > 0) {
        selectedCategory.value = MY_TAB;
      } else if (classic) {
        selectedCategory.value = classic.classify_id;
      } else if (firstNonAlbum) {
        selectedCategory.value = firstNonAlbum.classify_id;
      }
    }

    if (selectedCategory.value !== MY_TAB) {
      await loadStoreCategory(selectedCategory.value, true);
    }
  } catch (err) {
    storeError.value = String(err);
  } finally {
    isLoadingCategories.value = false;
  }
}

function selectCategory(id: number) {
  if (selectedCategory.value === id) return;
  selectedCategory.value = id;
  searchQuery.value = '';
  storeError.value = '';
  if (id === MY_TAB) {
    checkVisibleConfigs(cloudClocks.value.map((c) => c.clock_id));
  } else {
    void loadStoreCategory(id, true);
  }
}

async function refreshAll() {
  clearClockConfigCache();
  reloadLocal();
  await Promise.allSettled([loadCloudClocks(), loadCatalogue(false)]);
}

async function activateClock(clockId: number) {
  if (!clockId || clockId <= 0 || switchingId.value !== null) return;
  switchingId.value = clockId;
  try {
    await astrotooSelectClock(props.deviceIp, props.device.device_id, clockId);
    ElMessage.success(t('astrotoo.switched', { id: clockId }));
    emit('selected', clockId);
    byIdOpen.value = false;
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    switchingId.value = null;
  }
}

function openLocalWatchface(wf: SavedAstroTooWatchface) {
  router.push({
    path: `/device/${encodeURIComponent(props.deviceIp)}/display`,
    query: { watchface: wf.id },
  });
}

async function customizeStoreClock(clock: AstroTooStoreClock) {
  if (importingId.value !== null) return;
  importingId.value = clock.clock_id;
  try {
    const detail = await astrotooGetStoreClockDetail(props.device.device_id, clock.clock_id);
    const list = loadAstroTooWatchfaces(props.deviceIp);
    const wf: SavedAstroTooWatchface = {
      id: createAstroTooId(),
      name: detail.name || clock.name || `Clock #${clock.clock_id}`,
      clockId: 0,
      backgroundColor: '#0f1219',
      ...(detail.device_image_url
        ? { backgroundImage: { type: 'url', source: detail.device_image_url } }
        : {}),
      items: detail.items.map((item, idx) => normalizeAstroTooItem(item, idx)),
      updatedAt: Date.now(),
    };
    list.push(wf);
    saveAstroTooWatchfaces(props.deviceIp, list);
    ElMessage.success(t('astrotoo.gallery.importedDraft', { name: wf.name }));
    router.push({
      path: `/device/${encodeURIComponent(props.deviceIp)}/display`,
      query: { watchface: wf.id },
    });
  } catch (err) {
    ElMessage.error(String(err));
  } finally {
    importingId.value = null;
  }
}

onMounted(async () => {
  reloadLocal();
  await loadCloudClocks();
  await loadCatalogue(true);
});

watch(
  () => props.deviceIp,
  async () => {
    reloadLocal();
    await loadCloudClocks();
    await loadCatalogue(true);
  },
);
</script>

<template>
  <section class="app-card gallery-card">
    <div class="app-card-header gallery-header">
      <div class="gallery-title-block">
        <div class="app-card-title">{{ t('astrotoo.gallery.title') }}</div>
        <div class="app-muted gallery-subtitle">{{ t('astrotoo.gallery.subtitle') }}</div>
      </div>
      <div class="gallery-tools">
        <el-input
          v-model="searchQuery"
          :prefix-icon="Search"
          :placeholder="t('astrotoo.gallery.searchPlaceholder')"
          clearable
          size="small"
          class="gallery-search"
        />
        <el-popover
          v-model:visible="byIdOpen"
          trigger="click"
          placement="bottom-end"
          :width="240"
          :teleported="true"
        >
          <template #reference>
            <el-button size="small" :icon="Key">{{ t('astrotoo.gallery.byId') }}</el-button>
          </template>
          <div class="by-id-popover">
            <div class="by-id-label">{{ t('astrotoo.control.byIdDesc') }}</div>
            <div class="by-id-row">
              <el-input-number
                v-model="manualClockId"
                :min="1"
                :controls="false"
                size="small"
                :placeholder="t('astrotoo.control.clockIdPlaceholder')"
              />
              <el-button
                type="primary"
                size="small"
                :loading="switchingId === manualClockId"
                :disabled="!manualClockId"
                @click="manualClockId && activateClock(manualClockId)"
              >
                {{ t('astrotoo.control.switch') }}
              </el-button>
            </div>
          </div>
        </el-popover>
        <el-tooltip :content="t('control.refresh')" placement="top">
          <el-button
            :icon="Refresh"
            text
            circle
            :loading="isLoadingCategories || isLoadingClocks"
            @click="refreshAll"
          />
        </el-tooltip>
      </div>
    </div>

    <div class="app-card-body gallery-body">
      <el-tabs
        :model-value="String(selectedCategory)"
        class="gallery-tabs"
        @tab-change="(name) => selectCategory(Number(name))"
      >
        <el-tab-pane :name="String(MY_TAB)">
          <template #label>
            <span class="tab-label">
              <span>{{ t('astrotoo.gallery.myTab') }}</span>
              <span v-if="localWatchfaces.length + cloudClocks.length" class="cat-count">
                {{ localWatchfaces.length + filteredCloudClocks.length }}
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
        :title="t('astrotoo.gallery.loadError')"
        :description="storeError"
        type="warning"
        :closable="false"
        show-icon
      >
        <el-button size="small" @click="loadCatalogue(false)">{{ t('common.retry') }}</el-button>
      </el-alert>

      <template v-if="selectedCategory === MY_TAB">
        <div v-if="filteredLocalClocks.length === 0 && filteredCloudClocks.length === 0" class="gallery-empty app-muted">
          {{ t('astrotoo.gallery.myEmpty') }}
        </div>
        <div v-else class="watchface-grid">
          <div
            v-for="wf in filteredLocalClocks"
            :key="wf.id"
            class="wf-card"
            :class="{
              'is-active': wf.clockId > 0 && wf.clockId === activeClockId,
              'is-loading': switchingId === wf.clockId,
            }"
            role="button"
            tabindex="0"
            @click="wf.clockId > 0 ? activateClock(wf.clockId) : openLocalWatchface(wf)"
          >
            <div class="wf-thumb-frame">
              <AstroTooThumb :watchface="wf" :size="120" class="wf-thumb-canvas" />
              <span v-if="wf.clockId > 0 && wf.clockId === activeClockId" class="wf-active-badge">
                <el-icon><Check /></el-icon>
              </span>
              <button
                type="button"
                class="wf-edit-btn"
                :title="t('astrotoo.gallery.customize')"
                @click.stop="openLocalWatchface(wf)"
              >
                <el-icon><Edit /></el-icon>
              </button>
            </div>
            <div class="wf-card-name" :title="wf.name">{{ wf.name }}</div>
            <div class="wf-card-meta">
              <el-tag size="small" :type="wf.clockId > 0 ? 'success' : 'info'" effect="plain">
                {{ wf.clockId > 0 ? t('astrotoo.gallery.onDevice') : t('astrotoo.editor.draft') }}
              </el-tag>
            </div>
          </div>

          <div
            v-for="clock in filteredCloudClocks"
            :key="clock.clock_id"
            class="wf-card"
            :class="{
              'is-active': clock.clock_id === activeClockId,
              'is-loading': switchingId === clock.clock_id,
            }"
            role="button"
            tabindex="0"
            @click="activateClock(clock.clock_id)"
          >
            <div class="wf-thumb-frame wf-thumb-placeholder">
              <span class="wf-placeholder-text app-mono">#{{ clock.clock_id }}</span>
              <span v-if="clock.clock_id === activeClockId" class="wf-active-badge">
                <el-icon><Check /></el-icon>
              </span>
              <div v-if="clockHasConfig(clock.clock_id)" class="wf-card-actions">
                <button
                  type="button"
                  class="wf-icon-btn"
                  :title="t('astrotoo.control.configure')"
                  @click.stop="openClockConfig(clock.clock_id, clock.name)"
                >
                  <el-icon><Setting /></el-icon>
                </button>
              </div>
            </div>
            <div class="wf-card-name" :title="clock.name">{{ clock.name || `#${clock.clock_id}` }}</div>
            <div class="wf-card-meta">
              <el-tag size="small" :type="statusTagType(clock.status)" effect="plain">
                {{ statusLabel(clock.status) }}
              </el-tag>
            </div>
          </div>
        </div>
      </template>

      <template v-else>
        <div v-loading="isLoadingClocks" class="store-grid-wrap">
          <div v-if="!isLoadingClocks && filteredStoreClocks.length === 0 && !storeError" class="gallery-empty app-muted">
            {{ t('astrotoo.gallery.empty') }}
          </div>
          <div v-else class="watchface-grid">
            <div
              v-for="clock in filteredStoreClocks"
              :key="clock.clock_id"
              class="wf-card"
              :class="{
                'is-active': clock.clock_id === activeClockId,
                'is-loading': switchingId === clock.clock_id,
              }"
              role="button"
              tabindex="0"
              @click="activateClock(clock.clock_id)"
            >
              <div class="wf-thumb-frame">
                <img
                  v-if="clock.preview_url"
                  :src="clock.preview_url"
                  :alt="clock.name"
                  loading="lazy"
                  draggable="false"
                />
                <span v-else class="wf-placeholder-text app-mono">#{{ clock.clock_id }}</span>
                <span v-if="clock.clock_id === activeClockId" class="wf-active-badge">
                  <el-icon><Check /></el-icon>
                </span>
                <div class="wf-card-actions">
                  <button
                    v-if="clockHasConfig(clock.clock_id)"
                    type="button"
                    class="wf-icon-btn"
                    :title="t('astrotoo.control.configure')"
                    @click.stop="openClockConfig(clock.clock_id, clock.name, clock.preview_url)"
                  >
                    <el-icon><Setting /></el-icon>
                  </button>
                  <button
                    type="button"
                    class="wf-icon-btn"
                    :title="t('astrotoo.gallery.customize')"
                    :disabled="importingId === clock.clock_id"
                    @click.stop="customizeStoreClock(clock)"
                  >
                    <el-icon><Edit /></el-icon>
                  </button>
                </div>
              </div>
              <div class="wf-card-name" :title="clock.name">{{ clock.name || `#${clock.clock_id}` }}</div>
              <div class="wf-card-meta app-muted">
                <span>{{ clock.clock_id === activeClockId ? t('astrotoo.gallery.active') : t('astrotoo.gallery.clickToShow') }}</span>
              </div>
            </div>
          </div>

          <div v-if="hasMore && !searchQuery.trim()" class="load-more-wrap">
            <el-button :loading="isLoadingMore" @click="loadStoreCategory(selectedCategory, false)">
              {{ t('astrotoo.gallery.loadMore') }}
            </el-button>
          </div>
        </div>
      </template>
    </div>

    <AstroTooClockConfigDrawer
      v-if="configTarget"
      v-model="configDrawerOpen"
      :device="device"
      :device-ip="deviceIp"
      :clock-id="configTarget.clockId"
      :clock-name="configTarget.name"
      :preview-url="configTarget.previewUrl"
      @applied="(id) => emit('selected', id)"
    />
  </section>
</template>

<style scoped>
.gallery-card {
  width: 100%;
}

.gallery-header {
  flex-wrap: wrap;
  gap: 12px;
}

.gallery-title-block {
  min-width: 0;
}

.gallery-subtitle {
  font-size: 12.5px;
  margin-top: 2px;
}

.gallery-tools {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.gallery-search {
  width: 210px;
}

.gallery-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.gallery-tabs :deep(.el-tabs__header) {
  margin-bottom: 0;
}

.gallery-tabs :deep(.el-tabs__content) {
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

.store-grid-wrap {
  min-height: 160px;
}

.watchface-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(138px, 1fr));
  gap: 12px;
}

.wf-card {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--el-border-color-light);
  border-radius: 12px;
  background: var(--el-fill-color-lighter);
  cursor: pointer;
  transition: border-color 0.15s, transform 0.15s, box-shadow 0.15s, opacity 0.15s;
}

.wf-card:hover {
  border-color: var(--el-color-primary-light-5);
  transform: translateY(-2px);
  box-shadow: 0 6px 18px rgba(16, 24, 40, 0.08);
}

.wf-card.is-active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.wf-card.is-loading {
  opacity: 0.65;
  pointer-events: none;
}

.wf-thumb-frame {
  position: relative;
  width: 100%;
  aspect-ratio: 1;
  border-radius: 9px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  display: flex;
  align-items: center;
  justify-content: center;
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.06);
}

.wf-thumb-frame img,
.wf-thumb-canvas {
  display: block;
  width: 100% !important;
  height: 100% !important;
  object-fit: cover;
  border-radius: 0 !important;
}

.wf-thumb-placeholder {
  background-image: radial-gradient(rgba(255, 255, 255, 0.1) 1px, transparent 1.2px);
  background-size: 8px 8px;
}

.wf-placeholder-text {
  font-size: 13px;
  color: rgba(255, 255, 255, 0.6);
}

.wf-active-badge {
  position: absolute;
  top: 6px;
  left: 6px;
  width: 22px;
  height: 22px;
  border-radius: 50%;
  background: var(--el-color-primary);
  color: #fff;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.35);
}

.wf-card-actions {
  position: absolute;
  top: 6px;
  right: 6px;
  display: flex;
  gap: 4px;
  opacity: 0;
  transition: opacity 0.15s;
}

.wf-card:hover .wf-card-actions,
.wf-card-actions:focus-within {
  opacity: 1;
}

.wf-icon-btn {
  width: 26px;
  height: 26px;
  border: none;
  border-radius: 7px;
  background: rgba(15, 17, 21, 0.74);
  color: #fff;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background-color 0.15s;
}

.wf-icon-btn:hover {
  background: var(--el-color-primary);
}

.wf-edit-btn {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 26px;
  height: 26px;
  border: none;
  border-radius: 7px;
  background: rgba(15, 17, 21, 0.72);
  color: #fff;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  opacity: 0;
  transition: opacity 0.15s, background-color 0.15s;
}

.wf-card:hover .wf-edit-btn,
.wf-edit-btn:focus-visible {
  opacity: 1;
}

.wf-edit-btn:hover {
  background: var(--el-color-primary);
}

.wf-card-name {
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.wf-card-meta {
  font-size: 11px;
  min-height: 20px;
  display: flex;
  align-items: center;
}

.gallery-empty {
  padding: 36px 16px;
  text-align: center;
  font-size: 13px;
}

.load-more-wrap {
  display: flex;
  justify-content: center;
  margin-top: 16px;
}

.by-id-popover {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.by-id-label {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.by-id-row {
  display: flex;
  gap: 8px;
}

.by-id-row .el-input-number {
  flex: 1;
}
</style>
