<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Setting } from '@element-plus/icons-vue';

import {
  astrotooGetClockConfig,
  astrotooGetSubClocks,
  astrotooSetClockConfig,
} from '../../api/astrotoo';
import { reportWriteFailure } from '../../composables/useDeviceStatus';
import {
  detectSearchFieldKind,
  presetsForKind,
  type ConfigSearchPreset,
} from '../../utils/astrotooConfigPresets';
import type { DivoomDevice } from '../../types/device';
import type {
  AstroTooClockConfigItem,
  AstroTooClockConfigUpdateItem,
  AstroTooStoreClock,
} from '../../types/astrotoo';

const props = defineProps<{
  modelValue: boolean;
  device: DivoomDevice;
  deviceIp: string;
  clockId: number;
  clockName: string;
  previewUrl?: string | null;
}>();

const emit = defineEmits<{
  'update:modelValue': [value: boolean];
  applied: [clockId: number];
}>();

const { t, locale } = useI18n();

const isLoading = ref(false);
const isSaving = ref(false);
const loadError = ref('');
const items = ref<AstroTooClockConfigItem[]>([]);

/** Sub-clock catalogues keyed by ItemType (>= 1000). */
const subClockOptions = ref<Record<number, AstroTooStoreClock[]>>({});
/** Nested editable configs keyed by SubClockId. */
const subConfigs = ref<Record<number, AstroTooClockConfigItem[]>>({});
const subConfigLoading = ref<Record<number, boolean>>({});

const language = computed(() => (locale.value.toLowerCase().startsWith('zh') ? 'zh-hans' : 'en'));
const hasDeviceId = computed(() => !!props.device.device_id && props.device.device_id > 0);

const visibleItems = computed(() =>
  items.value.filter(
    (it) => !it.invisible && it.item_type !== 62 && it.item_type !== 63,
  ),
);
const hasEditableFields = computed(() =>
  visibleItems.value.some((it) => it.item_type !== 6),
);

function isHiddenItem(it: AstroTooClockConfigItem): boolean {
  return it.invisible || it.item_type === 62 || it.item_type === 63;
}

function searchOptionsFor(item: AstroTooClockConfigItem): ConfigSearchPreset[] {
  const kind = detectSearchFieldKind(item.item_id);
  const base = presetsForKind(kind);
  if (item.item_value && !base.some((p) => p.value === item.item_value)) {
    return [
      { value: item.item_value, label: item.item_value_name || item.item_value },
      ...base,
    ];
  }
  return base;
}

function onSearchSelect(item: AstroTooClockConfigItem, value: string) {
  item.item_value = value;
  const preset = searchOptionsFor(item).find((p) => p.value === value);
  item.item_value_name = preset ? preset.label : value;
}

function onSelectionChange(item: AstroTooClockConfigItem, value: string) {
  item.item_value = value;
  const idx = item.selection_ids.indexOf(value);
  item.item_value_name = idx >= 0 ? (item.selection_names[idx] ?? value) : value;
}

function unixToDate(raw: string): Date | null {
  const secs = Number(raw);
  if (!Number.isFinite(secs) || secs <= 0) return null;
  return new Date(secs * 1000);
}

function onDateChange(item: AstroTooClockConfigItem, date: Date | null) {
  if (!date) {
    item.item_value = '';
    return;
  }
  item.item_value = String(Math.floor(date.getTime() / 1000));
}

function placeholderForSearch(item: AstroTooClockConfigItem): string {
  const kind = detectSearchFieldKind(item.item_id);
  if (kind === 'youtube') return t('astrotoo.config.placeholderYoutube');
  if (kind === 'crypto') return 'BTC, ETH, SOL…';
  if (kind === 'usStock') return 'AAPL, NVDA, TSLA…';
  if (kind === 'currency') return 'USD, EUR, RUB…';
  return t('astrotoo.config.placeholderGeneric');
}

function subClockIdOf(item: AstroTooClockConfigItem): number {
  const id = Number(item.item_value);
  return Number.isFinite(id) && id > 0 ? Math.trunc(id) : 0;
}

async function ensureSubClockOptions(clockType: number) {
  if (clockType in subClockOptions.value) return;
  try {
    subClockOptions.value[clockType] = await astrotooGetSubClocks(
      props.device.device_id,
      clockType,
      language.value,
    );
  } catch (err) {
    console.warn('[AstroToo] Failed to load sub-clocks for type', clockType, err);
    subClockOptions.value[clockType] = [];
  }
}

async function loadSubClockConfig(subId: number) {
  if (!subId || subId <= 0) return;
  subConfigLoading.value[subId] = true;
  try {
    const cfg = await astrotooGetClockConfig(props.device.device_id, subId, language.value);
    subConfigs.value[subId] = cfg.items;
  } catch (err) {
    console.warn('[AstroToo] Failed to load sub-clock config', subId, err);
    subConfigs.value[subId] = [];
  } finally {
    subConfigLoading.value[subId] = false;
  }
}

async function onSubClockChange(item: AstroTooClockConfigItem, value: string | number) {
  const strVal = String(value);
  item.item_value = strVal;
  const opts = subClockOptions.value[item.item_type] ?? [];
  const chosen = opts.find((o) => String(o.clock_id) === strVal);
  item.item_value_name = chosen?.name ?? '';
  const numId = Number(strVal);
  if (numId > 0) await loadSubClockConfig(numId);
}

function visibleSubItems(subId: number): AstroTooClockConfigItem[] {
  return (subConfigs.value[subId] ?? []).filter((it) => !isHiddenItem(it));
}

async function loadConfig() {
  if (!props.clockId || props.clockId <= 0) return;
  isLoading.value = true;
  loadError.value = '';
  items.value = [];
  subClockOptions.value = {};
  subConfigs.value = {};
  subConfigLoading.value = {};
  try {
    const cfg = await astrotooGetClockConfig(
      props.device.device_id,
      props.clockId,
      language.value,
    );
    items.value = cfg.items;
    const subItems = cfg.items.filter((it) => it.item_type >= 1000 && !it.invisible);
    await Promise.allSettled(
      subItems.flatMap((it) => {
        const jobs: Promise<unknown>[] = [ensureSubClockOptions(it.item_type)];
        const subId = subClockIdOf(it);
        if (subId > 0) jobs.push(loadSubClockConfig(subId));
        return jobs;
      }),
    );
  } catch (err) {
    loadError.value = String(err);
  } finally {
    isLoading.value = false;
  }
}

function toUpdates(list: AstroTooClockConfigItem[]): AstroTooClockConfigUpdateItem[] {
  return list
    .filter((it) => it.item_type !== 6 && it.item_type !== 122)
    .map((it) => ({
      item_type: it.item_type,
      item_id: it.item_id,
      item_value: it.item_value,
      item_value_name: it.item_value_name,
    }));
}

async function handleSave() {
  if (!hasDeviceId.value || isSaving.value) return;
  isSaving.value = true;
  try {
    // Save nested sub-clock configs first so the device picks them up when the main clock refreshes.
    const savedSubs = new Set<number>();
    for (const item of items.value) {
      if (item.item_type < 1000) continue;
      const subId = subClockIdOf(item);
      if (subId <= 0 || savedSubs.has(subId)) continue;
      const subList = subConfigs.value[subId];
      if (!subList || subList.length === 0) continue;
      const updates = toUpdates(subList);
      if (updates.length === 0) continue;
      await astrotooSetClockConfig({
        ipAddress: props.deviceIp,
        deviceId: props.device.device_id,
        clockId: subId,
        items: updates,
        applyOnDevice: false,
      });
      savedSubs.add(subId);
    }

    await astrotooSetClockConfig({
      ipAddress: props.deviceIp,
      deviceId: props.device.device_id,
      clockId: props.clockId,
      items: toUpdates(items.value),
      applyOnDevice: true,
    });

    ElMessage.success(t('astrotoo.config.saved'));
    emit('applied', props.clockId);
    emit('update:modelValue', false);
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isSaving.value = false;
  }
}

watch(
  () => [props.modelValue, props.clockId] as const,
  ([open]) => {
    if (open) void loadConfig();
  },
);
</script>

<template>
  <el-drawer
    :model-value="modelValue"
    size="480px"
    destroy-on-close
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <div class="drawer-head">
        <div class="drawer-thumb">
          <img v-if="previewUrl" :src="previewUrl" :alt="clockName" draggable="false" />
          <el-icon v-else><Setting /></el-icon>
        </div>
        <div class="drawer-title-wrap">
          <div class="drawer-title">{{ clockName || `#${clockId}` }}</div>
          <div class="drawer-sub app-muted">
            <span>{{ t('astrotoo.config.title') }}</span>
            <span class="app-mono"> · #{{ clockId }}</span>
          </div>
        </div>
      </div>
    </template>

    <div v-loading="isLoading" class="drawer-body">
      <el-alert
        v-if="!hasDeviceId"
        :title="t('astrotoo.config.noDeviceId')"
        type="warning"
        :closable="false"
        show-icon
      />

      <el-alert
        v-if="loadError"
        :title="loadError"
        type="error"
        :closable="false"
        show-icon
      >
        <el-button size="small" @click="loadConfig">{{ t('common.retry') }}</el-button>
      </el-alert>

      <div v-else-if="!isLoading && !hasEditableFields" class="empty-state app-muted">
        <el-icon class="empty-icon"><Setting /></el-icon>
        <p>{{ t('astrotoo.config.noSettings') }}</p>
      </div>

      <template v-else>
        <div
          v-for="(item, idx) in visibleItems"
          :key="`${item.item_type}-${item.item_id}-${idx}`"
          class="cfg-block"
        >
          <!-- Section header -->
          <div v-if="item.item_type === 6" class="cfg-section-title">
            {{ item.item_name }}
          </div>

          <!-- Switch -->
          <div v-else-if="item.item_type === 2" class="cfg-switch-row">
            <span class="cfg-label">{{ item.item_name || item.item_id }}</span>
            <el-switch
              v-model="item.item_value"
              active-value="1"
              inactive-value="0"
            />
          </div>

          <!-- Text input -->
          <div v-else-if="item.item_type === 0" class="cfg-field">
            <span class="cfg-label">{{ item.item_name || item.item_id }}</span>
            <el-input v-model="item.item_value" clearable />
          </div>

          <!-- Select dropdown -->
          <div v-else-if="item.item_type === 7" class="cfg-field">
            <span class="cfg-label">{{ item.item_name || item.item_id }}</span>
            <el-select
              :model-value="item.item_value"
              fit-input-width
              placement="bottom-start"
              @change="(v: string) => onSelectionChange(item, v)"
            >
              <el-option
                v-for="(sid, sidx) in item.selection_ids"
                :key="sid"
                :label="item.selection_names[sidx] ?? sid"
                :value="sid"
              />
            </el-select>
          </div>

          <!-- Unix date picker -->
          <div v-else-if="item.item_type === 41" class="cfg-field">
            <span class="cfg-label">{{ item.item_name || item.item_id }}</span>
            <el-date-picker
              :model-value="unixToDate(item.item_value)"
              type="date"
              style="width: 100%"
              @update:model-value="(d: Date | null) => onDateChange(item, d)"
            />
          </div>

          <!-- Search / preset field (world clock, crypto, stocks, currency, youtube, etc.) -->
          <div v-else-if="item.item_type === 8" class="cfg-field">
            <span class="cfg-label">
              {{ item.item_name || item.item_id }}
              <span v-if="item.item_value_name && searchOptionsFor(item).length === 0" class="cfg-hint">
                ({{ item.item_value_name }})
              </span>
            </span>
            <el-select
              v-if="searchOptionsFor(item).length > 0"
              :model-value="item.item_value"
              filterable
              allow-create
              default-first-option
              fit-input-width
              placement="bottom-start"
              :placeholder="placeholderForSearch(item)"
              @change="(v: string) => onSearchSelect(item, v)"
            >
              <el-option
                v-for="opt in searchOptionsFor(item)"
                :key="opt.value"
                :label="opt.label"
                :value="opt.value"
              />
            </el-select>
            <el-input
              v-else
              v-model="item.item_value"
              :placeholder="placeholderForSearch(item)"
              clearable
            />
          </div>

          <!-- Sub-widget selector + nested config -->
          <div v-else-if="item.item_type >= 1000" class="cfg-field">
            <span class="cfg-label">
              {{ item.item_name === 'EngDispName' || !item.item_name ? t('astrotoo.config.subWidget') : item.item_name }}
            </span>
            <el-select
              :model-value="item.item_value"
              fit-input-width
              placement="bottom-start"
              @change="(v: string) => onSubClockChange(item, v)"
            >
              <el-option
                v-if="item.item_value && !(subClockOptions[item.item_type] ?? []).some((o) => String(o.clock_id) === item.item_value)"
                :label="item.item_value_name || `#${item.item_value}`"
                :value="item.item_value"
              />
              <el-option
                v-for="opt in subClockOptions[item.item_type] ?? []"
                :key="opt.clock_id"
                :label="opt.name"
                :value="String(opt.clock_id)"
              >
                <span class="sub-option">
                  <img v-if="opt.preview_url" :src="opt.preview_url" :alt="opt.name" class="sub-option-thumb" />
                  <span class="sub-option-name">{{ opt.name }}</span>
                </span>
              </el-option>
            </el-select>

            <div
              v-if="subClockIdOf(item) > 0 && (subConfigLoading[subClockIdOf(item)] || visibleSubItems(subClockIdOf(item)).length > 0)"
              v-loading="subConfigLoading[subClockIdOf(item)]"
              class="sub-config-box"
            >
              <div class="sub-config-head">{{ t('astrotoo.config.subSettings') }}</div>
              <div
                v-for="(sub, sidx) in visibleSubItems(subClockIdOf(item))"
                :key="`${sub.item_type}-${sub.item_id}-${sidx}`"
                class="cfg-block"
              >
                <div v-if="sub.item_type === 6" class="cfg-section-title small">
                  {{ sub.item_name }}
                </div>
                <div v-else-if="sub.item_type === 2" class="cfg-switch-row">
                  <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                  <el-switch v-model="sub.item_value" active-value="1" inactive-value="0" />
                </div>
                <div v-else-if="sub.item_type === 7" class="cfg-field">
                  <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                  <el-select
                    :model-value="sub.item_value"
                    fit-input-width
                    placement="bottom-start"
                    @change="(v: string) => onSelectionChange(sub, v)"
                  >
                    <el-option
                      v-for="(sid, oidx) in sub.selection_ids"
                      :key="sid"
                      :label="sub.selection_names[oidx] ?? sid"
                      :value="sid"
                    />
                  </el-select>
                </div>
                <div v-else-if="sub.item_type === 8" class="cfg-field">
                  <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                  <el-select
                    v-if="searchOptionsFor(sub).length > 0"
                    :model-value="sub.item_value"
                    filterable
                    allow-create
                    default-first-option
                    fit-input-width
                    placement="bottom-start"
                    :placeholder="placeholderForSearch(sub)"
                    @change="(v: string) => onSearchSelect(sub, v)"
                  >
                    <el-option
                      v-for="opt in searchOptionsFor(sub)"
                      :key="opt.value"
                      :label="opt.label"
                      :value="opt.value"
                    />
                  </el-select>
                  <el-input
                    v-else
                    v-model="sub.item_value"
                    :placeholder="placeholderForSearch(sub)"
                    clearable
                  />
                </div>
                <div v-else-if="sub.item_type === 0" class="cfg-field">
                  <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                  <el-input v-model="sub.item_value" clearable />
                </div>
              </div>
            </div>
          </div>

          <!-- OAuth / mobile app-only login notice -->
          <el-alert
            v-else-if="item.item_type === 122"
            :title="t('astrotoo.config.appOnlyLogin')"
            type="info"
            :closable="false"
            show-icon
          />

          <!-- Fallback generic text input -->
          <div v-else class="cfg-field">
            <span class="cfg-label">{{ item.item_name || item.item_id }}</span>
            <el-input v-model="item.item_value" />
          </div>
        </div>
      </template>
    </div>

    <template #footer>
      <div class="drawer-footer">
        <el-button @click="emit('update:modelValue', false)">{{ t('common.cancel') }}</el-button>
        <el-button
          type="primary"
          :loading="isSaving"
          :disabled="!hasDeviceId || !hasEditableFields || isLoading"
          @click="handleSave"
        >
          {{ t('astrotoo.config.saveAndApply') }}
        </el-button>
      </div>
    </template>
  </el-drawer>
</template>

<style scoped>
.drawer-head {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
}

.drawer-thumb {
  width: 44px;
  height: 44px;
  border-radius: 10px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  color: rgba(255, 255, 255, 0.7);
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.drawer-thumb img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.drawer-title-wrap {
  min-width: 0;
}

.drawer-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--el-text-color-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.drawer-sub {
  font-size: 12.5px;
}

.drawer-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 120px;
}

.cfg-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.cfg-section-title {
  margin-top: 6px;
  padding-bottom: 6px;
  border-bottom: 1px solid var(--el-border-color-lighter);
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--el-text-color-secondary);
}

.cfg-section-title.small {
  margin-top: 2px;
  font-size: 11px;
}

.cfg-switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 6px 0;
}

.cfg-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.cfg-field :deep(.el-select) {
  width: 100%;
}

.cfg-label {
  font-size: 13px;
  font-weight: 500;
  color: var(--el-text-color-primary);
}

.cfg-hint {
  margin-left: 4px;
  font-weight: 400;
  color: var(--el-text-color-secondary);
}

.sub-option {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.sub-option-thumb {
  width: 24px;
  height: 24px;
  border-radius: 5px;
  object-fit: cover;
  background: var(--app-screen-bezel);
  flex-shrink: 0;
}

.sub-option-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sub-config-box {
  margin-top: 6px;
  padding: 12px;
  border-radius: var(--app-radius-sm);
  border: 1px solid var(--el-border-color-light);
  background: var(--el-fill-color-lighter);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sub-config-head {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--el-text-color-secondary);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.empty-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 8px;
  padding: 40px 16px;
}

.empty-icon {
  font-size: 32px;
  opacity: 0.5;
}

.drawer-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
