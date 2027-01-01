<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Delete, Plus, Setting } from '@element-plus/icons-vue';

import ClockPickerDialog from './ClockPickerDialog.vue';
import ClockPreviewImage from './ClockPreviewImage.vue';
import AstroTooThumb from '../astrotoo/AstroTooThumb.vue';
import {
  getClockConfig,
  getSubClocks,
  setClockConfig,
} from '../../api/clockStore';
import {
  getClockPreview,
  hasEditableClockConfig,
  prefetchClockPreviews,
  setClockConfigAvailability,
  setClockPreview,
} from '../../composables/useClockConfigCache';
import { isAstroToo } from '../../composables/useDevices';
import { reportWriteFailure } from '../../composables/useDeviceStatus';
import {
  detectSearchFieldKind,
  presetsForKind,
  type ConfigSearchPreset,
} from '../../utils/clockConfigPresets';
import { loadAstroTooWatchfaces } from '../../utils/astrotooStorage';
import type { DivoomDevice } from '../../types/device';
import type { SavedAstroTooWatchface } from '../../types/astrotoo';
import type {
  ClockConfigItem,
  ClockConfigUpdateItem,
  StoreClock,
} from '../../types/clockStore';

const props = withDefaults(
  defineProps<{
    modelValue: boolean;
    device: DivoomDevice;
    deviceIp: string;
    clockId: number;
    clockName: string;
    previewUrl?: string | null;
    lcdIndex?: number | null;
    lcdIndependence?: number | null;
    applyOnDevice?: boolean;
  }>(),
  {
    previewUrl: null,
    lcdIndex: null,
    lcdIndependence: null,
    applyOnDevice: true,
  },
);

const emit = defineEmits<{
  'update:modelValue': [value: boolean];
  applied: [clockId: number];
}>();

const { t, locale } = useI18n();

const isAstro = computed(() => isAstroToo(props.device));
const isLoading = ref(false);
const isSaving = ref(false);
const loadError = ref('');
const items = ref<ClockConfigItem[]>([]);

/** Sub-clock catalogues keyed by ItemType (>= 1000). */
const subClockOptions = ref<Record<number, StoreClock[]>>({});
/** Nested editable configs keyed by SubClockId. */
const subConfigs = ref<Record<number, ClockConfigItem[]>>({});
const subConfigLoading = ref<Record<number, boolean>>({});
const localWatchfaces = ref<SavedAstroTooWatchface[]>([]);

const pickerOpen = ref(false);
const pickerMode = ref<'replace' | 'append'>('replace');
const pickerTargetItem = ref<ClockConfigItem | null>(null);
const pickerAppendCtx = ref<{
  groupEndItem: ClockConfigItem;
  templateClock: ClockConfigItem;
  templateTime: ClockConfigItem | null;
} | null>(null);

const language = computed(() => (locale.value.toLowerCase().startsWith('zh') ? 'zh-hans' : 'en'));
const hasDeviceId = computed(() => !!props.device.device_id && props.device.device_id > 0);
const hasEditableFields = computed(() => hasEditableClockConfig(items.value));

function isConditionallyHidden(it: ClockConfigItem, list: ClockConfigItem[]): boolean {
  const controllerId = it.show_by_other_item_id?.trim();
  if (!controllerId) return false;
  const controller = list.find((candidate) => candidate.item_id === controllerId);
  if (!controller) return false;
  return controller.item_value !== it.show_by_other_item_value;
}

function isHiddenItem(it: ClockConfigItem, list: ClockConfigItem[]): boolean {
  return (
    it.invisible ||
    it.item_type === 26 ||
    it.item_type === 62 ||
    it.item_type === 63 ||
    isConditionallyHidden(it, list)
  );
}

type DisplayEntry =
  | {
      kind: 'playlist-slot';
      key: string;
      slotIndex: number;
      clockItem: ClockConfigItem;
      timeItem: ClockConfigItem | null;
      groupEndItem: ClockConfigItem | null;
      canRemove: boolean;
    }
  | {
      kind: 'playlist-add';
      key: string;
      groupEndItem: ClockConfigItem;
      templateClock: ClockConfigItem;
      templateTime: ClockConfigItem | null;
      currentCount: number;
      maxSlots: number;
    }
  | {
      kind: 'item';
      key: string;
      item: ClockConfigItem;
    };

function trailingIndexOf(itemId: string): string | null {
  const m = itemId.match(/(\d+)$/);
  return m ? m[1] : null;
}

function sameTrailingIndex(a: ClockConfigItem, b: ClockConfigItem): boolean {
  const ia = trailingIndexOf(a.item_id);
  const ib = trailingIndexOf(b.item_id);
  return ia !== null && ia === ib;
}

const displayEntries = computed<DisplayEntry[]>(() => {
  const entries: DisplayEntry[] = [];
  const list = items.value;

  let groupStartIdx = -1;
  let groupEndItem: ClockConfigItem | null = null;
  let maxSlots = 10;
  let groupSlots: { clockItem: ClockConfigItem; timeItem: ClockConfigItem | null }[] = [];

  const groupInfoByStart = new Map<
    number,
    { endItem: ClockConfigItem; endIdx: number; maxSlots: number; slotCount: number }
  >();
  for (let i = 0; i < list.length; i++) {
    if (list[i].item_type === 63) {
      let endIdx = -1;
      let count = 0;
      for (let j = i + 1; j < list.length; j++) {
        if (list[j].item_type === 62) {
          endIdx = j;
          break;
        }
        if (list[j].item_type === 34 && !list[j].invisible) count++;
      }
      if (endIdx >= 0 && count > 0) {
        const parsedMax = Number(list[i].item_value_name);
        groupInfoByStart.set(i, {
          endItem: list[endIdx],
          endIdx,
          maxSlots: Number.isFinite(parsedMax) && parsedMax > 0 ? Math.trunc(parsedMax) : 10,
          slotCount: count,
        });
      }
    }
  }

  for (let i = 0; i < list.length; i++) {
    const it = list[i];

    if (it.item_type === 63) {
      const info = groupInfoByStart.get(i);
      if (info) {
        groupStartIdx = i;
        groupEndItem = info.endItem;
        maxSlots = info.maxSlots;
        groupSlots = [];
      }
      continue;
    }

    if (it.item_type === 62) {
      if (groupStartIdx >= 0 && groupEndItem === it && groupSlots.length > 0 && groupSlots.length < maxSlots) {
        const first = groupSlots[0];
        entries.push({
          kind: 'playlist-add',
          key: `add-${i}-${it.item_id}`,
          groupEndItem: it,
          templateClock: first.clockItem,
          templateTime: first.timeItem,
          currentCount: groupSlots.length,
          maxSlots,
        });
      }
      groupStartIdx = -1;
      groupEndItem = null;
      groupSlots = [];
      continue;
    }

    if (isHiddenItem(it, list)) continue;

    if (it.item_type === 34) {
      const next = i + 1 < list.length ? list[i + 1] : null;
      const inGroup = groupStartIdx >= 0 && groupEndItem !== null;
      const pairNext =
        next &&
        !isHiddenItem(next, list) &&
        next.item_type === 7 &&
        (inGroup || sameTrailingIndex(it, next));

      const timeItem = pairNext ? next : null;
      if (pairNext) i++;

      if (inGroup && groupEndItem) {
        const info = groupInfoByStart.get(groupStartIdx);
        groupSlots.push({ clockItem: it, timeItem });
        entries.push({
          kind: 'playlist-slot',
          key: `slot-${groupStartIdx}-${groupSlots.length}-${it.item_id}`,
          slotIndex: groupSlots.length,
          clockItem: it,
          timeItem,
          groupEndItem,
          canRemove: (info?.slotCount ?? 0) > 1,
        });
        continue;
      }

      if (timeItem) {
        entries.push({
          kind: 'playlist-slot',
          key: `pair-${i}-${it.item_id}`,
          slotIndex: 0,
          clockItem: it,
          timeItem,
          groupEndItem: null,
          canRemove: false,
        });
        continue;
      }
    }

    entries.push({
      kind: 'item',
      key: `${it.item_type}-${it.item_id}-${i}`,
      item: it,
    });
  }

  return entries;
});

function clockIdOf(item: ClockConfigItem): number {
  const id = Number(item.item_value);
  return Number.isFinite(id) && id > 0 ? Math.trunc(id) : 0;
}

function clockMetaFor(item: ClockConfigItem) {
  const id = clockIdOf(item);
  const cached = id > 0 ? getClockPreview(props.device.device_type, id) : undefined;
  const localWf = isAstro.value && id > 0
    ? localWatchfaces.value.find((w) => w.clockId === id)
    : undefined;
  const name = cached?.name || localWf?.name || item.item_value_name || '';
  return {
    clockId: id,
    name,
    previewUrl: cached?.previewUrl || '',
    localWatchface: localWf ?? null,
    isLoadingPreview: Boolean(cached?.loading),
  };
}

const pickerSelectedClockId = computed(() => {
  if (pickerMode.value === 'replace' && pickerTargetItem.value) {
    return clockIdOf(pickerTargetItem.value);
  }
  return 0;
});

function openClockPickerFor(item: ClockConfigItem) {
  pickerMode.value = 'replace';
  pickerTargetItem.value = item;
  pickerAppendCtx.value = null;
  pickerOpen.value = true;
}

function openClockPickerToAdd(entry: Extract<DisplayEntry, { kind: 'playlist-add' }>) {
  pickerMode.value = 'append';
  pickerTargetItem.value = null;
  pickerAppendCtx.value = {
    groupEndItem: entry.groupEndItem,
    templateClock: entry.templateClock,
    templateTime: entry.templateTime,
  };
  pickerOpen.value = true;
}

function reindexPlaylistGroup(groupEndItem: ClockConfigItem) {
  const endIdx = items.value.indexOf(groupEndItem);
  if (endIdx < 0) return;
  let startIdx = -1;
  for (let i = endIdx - 1; i >= 0; i--) {
    if (items.value[i].item_type === 63) {
      startIdx = i;
      break;
    }
  }
  if (startIdx < 0) return;

  let slotNum = 0;
  for (let i = startIdx + 1; i < endIdx; i++) {
    const it = items.value[i];
    if (it.item_type === 34) {
      const prefix = it.item_id.replace(/\d+$/, '');
      it.item_id = `${prefix}${slotNum}`;
      const next = i + 1 < endIdx ? items.value[i + 1] : null;
      if (next && next.item_type === 7) {
        const nextPrefix = next.item_id.replace(/\d+$/, '');
        next.item_id = `${nextPrefix}${slotNum}`;
        i++;
      }
      slotNum++;
    }
  }
}

function onClockPicked(payload: { clockId: number; name: string; previewUrl: string }) {
  if (payload.previewUrl) {
    setClockPreview(props.device.device_type, payload.clockId, payload.name, payload.previewUrl);
  }
  if (pickerMode.value === 'replace' && pickerTargetItem.value) {
    pickerTargetItem.value.item_value = String(payload.clockId);
    pickerTargetItem.value.item_value_name = payload.name;
    return;
  }
  if (pickerMode.value === 'append' && pickerAppendCtx.value) {
    const { groupEndItem, templateClock, templateTime } = pickerAppendCtx.value;
    const endIdx = items.value.indexOf(groupEndItem);
    if (endIdx < 0) return;

    const newClock: ClockConfigItem = {
      ...templateClock,
      item_value: String(payload.clockId),
      item_value_name: payload.name,
      selection_ids: [...templateClock.selection_ids],
      selection_names: [...templateClock.selection_names],
    };

    const insertItems: ClockConfigItem[] = [newClock];
    if (templateTime) {
      const defaultVal = templateTime.selection_ids.includes('60')
        ? '60'
        : templateTime.item_value;
      const defaultIdx = templateTime.selection_ids.indexOf(defaultVal);
      insertItems.push({
        ...templateTime,
        item_value: defaultVal,
        item_value_name:
          defaultIdx >= 0
            ? (templateTime.selection_names[defaultIdx] ?? defaultVal)
            : templateTime.item_value_name,
        selection_ids: [...templateTime.selection_ids],
        selection_names: [...templateTime.selection_names],
      });
    }

    items.value.splice(endIdx, 0, ...insertItems);
    reindexPlaylistGroup(groupEndItem);
  }
}

function removePlaylistSlot(
  clockItem: ClockConfigItem,
  timeItem: ClockConfigItem | null,
  groupEndItem: ClockConfigItem | null,
) {
  const removeSet = new Set<ClockConfigItem>([clockItem]);
  if (timeItem) removeSet.add(timeItem);
  items.value = items.value.filter((it) => !removeSet.has(it));
  if (groupEndItem) reindexPlaylistGroup(groupEndItem);
}

function searchOptionsFor(item: ClockConfigItem): ConfigSearchPreset[] {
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

function onSearchSelect(item: ClockConfigItem, value: string) {
  item.item_value = value;
  const preset = searchOptionsFor(item).find((p) => p.value === value);
  item.item_value_name = preset ? preset.label : value;
}

function onSelectionChange(item: ClockConfigItem, value: string) {
  item.item_value = value;
  const idx = item.selection_ids.indexOf(value);
  item.item_value_name = idx >= 0 ? (item.selection_names[idx] ?? value) : value;
}

function unixToDate(raw: string): Date | null {
  const secs = Number(raw);
  if (!Number.isFinite(secs) || secs <= 0) return null;
  return new Date(secs * 1000);
}

function onDateChange(item: ClockConfigItem, date: Date | null) {
  if (!date) {
    item.item_value = '';
    return;
  }
  item.item_value = String(Math.floor(date.getTime() / 1000));
}

function placeholderForSearch(item: ClockConfigItem): string {
  const kind = detectSearchFieldKind(item.item_id);
  if (kind === 'youtube') return t('clockConfig.placeholderYoutube');
  if (kind === 'crypto') return 'BTC, ETH, SOL…';
  if (kind === 'usStock') return 'AAPL, NVDA, TSLA…';
  if (kind === 'currency') return 'USD, EUR, RUB…';
  return t('clockConfig.placeholderGeneric');
}

function subClockIdOf(item: ClockConfigItem): number {
  const id = Number(item.item_value);
  return Number.isFinite(id) && id > 0 ? Math.trunc(id) : 0;
}

async function ensureSubClockOptions(clockType: number) {
  if (clockType in subClockOptions.value) return;
  try {
    subClockOptions.value[clockType] = await getSubClocks(
      props.device.device_id,
      props.device.device_type,
      clockType,
      language.value,
    );
  } catch (err) {
    console.warn('[ClockConfig] Failed to load sub-clocks for type', clockType, err);
    subClockOptions.value[clockType] = [];
  }
}

async function loadSubClockConfig(subId: number) {
  if (!subId || subId <= 0) return;
  subConfigLoading.value[subId] = true;
  try {
    const cfg = await getClockConfig(
      props.device.device_id,
      props.device.device_type,
      subId,
      language.value,
    );
    subConfigs.value[subId] = cfg.items;
    const subClockIds = cfg.items
      .filter((it) => it.item_type === 34)
      .map(clockIdOf)
      .filter((id) => id > 0);
    if (subClockIds.length > 0) {
      void prefetchClockPreviews(props.device.device_type, props.device.device_id, subClockIds);
    }
  } catch (err) {
    console.warn('[ClockConfig] Failed to load sub-clock config', subId, err);
    subConfigs.value[subId] = [];
  } finally {
    subConfigLoading.value[subId] = false;
  }
}

async function onSubClockChange(item: ClockConfigItem, value: string | number) {
  const strVal = String(value);
  item.item_value = strVal;
  const opts = subClockOptions.value[item.item_type] ?? [];
  const chosen = opts.find((o) => String(o.clock_id) === strVal);
  item.item_value_name = chosen?.name ?? '';
  const numId = Number(strVal);
  if (numId > 0) await loadSubClockConfig(numId);
}

function visibleSubItems(subId: number): ClockConfigItem[] {
  const list = subConfigs.value[subId] ?? [];
  return list.filter((it) => !isHiddenItem(it, list));
}

let loadSeq = 0;

async function loadConfig() {
  if (!props.clockId || props.clockId <= 0) return;
  const seq = ++loadSeq;
  localWatchfaces.value = isAstro.value ? loadAstroTooWatchfaces(props.deviceIp) : [];
  isLoading.value = true;
  loadError.value = '';
  items.value = [];
  subClockOptions.value = {};
  subConfigs.value = {};
  subConfigLoading.value = {};
  try {
    const cfg = await getClockConfig(
      props.device.device_id,
      props.device.device_type,
      props.clockId,
      language.value,
    );
    if (seq !== loadSeq) return;
    items.value = cfg.items;
    setClockConfigAvailability(
      props.device.device_type,
      props.device.device_id,
      props.clockId,
      language.value,
      hasEditableClockConfig(cfg.items),
    );
    const previewIds = cfg.items
      .filter((it) => it.item_type === 34)
      .map(clockIdOf)
      .filter((id) => id > 0);
    if (previewIds.length > 0) {
      void prefetchClockPreviews(props.device.device_type, props.device.device_id, previewIds);
    }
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
    if (seq === loadSeq) loadError.value = String(err);
  } finally {
    if (seq === loadSeq) isLoading.value = false;
  }
}

function toUpdates(list: ClockConfigItem[]): ClockConfigUpdateItem[] {
  return list
    .filter(
      (it) =>
        it.item_type !== 6 &&
        it.item_type !== 26 &&
        it.item_type !== 104 &&
        it.item_type !== 122,
    )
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
    const savedSubs = new Set<number>();
    for (const item of items.value) {
      if (item.item_type < 1000) continue;
      const subId = subClockIdOf(item);
      if (subId <= 0 || savedSubs.has(subId)) continue;
      const subList = subConfigs.value[subId];
      if (!subList || subList.length === 0) continue;
      const updates = toUpdates(subList);
      if (updates.length === 0) continue;
      await setClockConfig({
        ipAddress: props.deviceIp,
        deviceId: props.device.device_id,
        deviceType: props.device.device_type,
        clockId: subId,
        items: updates,
        applyOnDevice: false,
      });
      savedSubs.add(subId);
    }

    await setClockConfig({
      ipAddress: props.deviceIp,
      deviceId: props.device.device_id,
      deviceType: props.device.device_type,
      clockId: props.clockId,
      items: toUpdates(items.value),
      applyOnDevice: props.applyOnDevice,
      lcdIndex: props.lcdIndex,
      lcdIndependence: props.lcdIndependence,
    });

    ElMessage.success(props.applyOnDevice ? t('clockConfig.saved') : t('clockConfig.savedCloudOnly'));
    emit('applied', props.clockId);
    emit('update:modelValue', false);
  } catch (err) {
    reportWriteFailure(props.deviceIp, err);
  } finally {
    isSaving.value = false;
  }
}

watch(
  () => [props.modelValue, props.clockId, props.deviceIp] as const,
  ([open]) => {
    if (open) void loadConfig();
  },
  { immediate: true },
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
          <ClockPreviewImage
            v-if="previewUrl"
            :src="previewUrl"
            :alt="clockName"
          />
          <el-icon v-else><Setting /></el-icon>
        </div>
        <div class="drawer-title-wrap">
          <div class="drawer-title">{{ clockName || `#${clockId}` }}</div>
          <div class="drawer-sub app-muted">
            <span>{{ t('clockConfig.title') }}</span>
            <span class="app-mono"> · #{{ clockId }}</span>
          </div>
        </div>
      </div>
    </template>

    <div v-loading="isLoading" class="drawer-body">
      <el-alert
        v-if="!hasDeviceId"
        :title="t('clockConfig.noDeviceId')"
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
        <p>{{ t('clockConfig.noSettings') }}</p>
      </div>

      <template v-else>
        <div
          v-for="entry in displayEntries"
          :key="entry.key"
          class="cfg-block"
        >
          <!-- Repeatable playlist slot (Select clock + Play time) -->
          <div v-if="entry.kind === 'playlist-slot'" class="clock-slot-card">
            <button
              type="button"
              class="clock-slot-thumb"
              :title="t('clockConfig.changeClock')"
              @click="openClockPickerFor(entry.clockItem)"
            >
              <ClockPreviewImage
                v-if="clockMetaFor(entry.clockItem).previewUrl"
                :src="clockMetaFor(entry.clockItem).previewUrl"
                :alt="clockMetaFor(entry.clockItem).name || `#${clockMetaFor(entry.clockItem).clockId}`"
                :fallback-label="clockMetaFor(entry.clockItem).clockId ? `#${clockMetaFor(entry.clockItem).clockId}` : '—'"
              />
              <AstroTooThumb
                v-else-if="clockMetaFor(entry.clockItem).localWatchface"
                :watchface="clockMetaFor(entry.clockItem).localWatchface!"
                :size="56"
                class="clock-slot-thumb-canvas"
              />
              <span v-else class="clock-slot-thumb-fallback app-mono">
                {{ clockMetaFor(entry.clockItem).clockId ? `#${clockMetaFor(entry.clockItem).clockId}` : '—' }}
              </span>
            </button>

            <div class="clock-slot-main">
              <div class="clock-slot-top">
                <div class="clock-slot-title-wrap">
                  <span v-if="entry.slotIndex > 0" class="clock-slot-index">#{{ entry.slotIndex }}</span>
                  <span class="clock-slot-name" :title="clockMetaFor(entry.clockItem).name">
                    {{
                      clockMetaFor(entry.clockItem).name ||
                      (clockMetaFor(entry.clockItem).clockId
                        ? `#${clockMetaFor(entry.clockItem).clockId}`
                        : t('clockConfig.noClockSelected'))
                    }}
                  </span>
                  <span v-if="clockMetaFor(entry.clockItem).clockId" class="clock-slot-id app-mono app-muted">
                    #{{ clockMetaFor(entry.clockItem).clockId }}
                  </span>
                </div>
                <div class="clock-slot-actions">
                  <el-button size="small" @click="openClockPickerFor(entry.clockItem)">
                    {{ clockMetaFor(entry.clockItem).clockId ? t('clockConfig.changeClock') : t('clockConfig.chooseClock') }}
                  </el-button>
                  <el-tooltip
                    v-if="entry.canRemove"
                    :content="t('clockConfig.removeSlot')"
                    placement="top"
                  >
                    <el-button
                      size="small"
                      text
                      circle
                      class="slot-remove-btn"
                      :icon="Delete"
                      @click="removePlaylistSlot(entry.clockItem, entry.timeItem, entry.groupEndItem)"
                    />
                  </el-tooltip>
                </div>
              </div>

              <div v-if="entry.timeItem" class="clock-slot-time-row">
                <span class="clock-slot-time-label app-muted">
                  {{ entry.timeItem.item_name || entry.timeItem.item_id }}
                </span>
                <el-select
                  :model-value="entry.timeItem.item_value"
                  size="small"
                  fit-input-width
                  placement="bottom-start"
                  class="clock-slot-time-select"
                  @change="(v: string) => onSelectionChange(entry.timeItem!, v)"
                >
                  <el-option
                    v-for="(sid, sidx) in entry.timeItem.selection_ids"
                    :key="sid"
                    :label="entry.timeItem.selection_names[sidx] ?? sid"
                    :value="sid"
                  />
                </el-select>
              </div>
            </div>
          </div>

          <!-- Add slot button for repeatable clock playlist group -->
          <el-button
            v-else-if="entry.kind === 'playlist-add'"
            :icon="Plus"
            class="slot-add-btn"
            @click="openClockPickerToAdd(entry)"
          >
            {{ t('clockConfig.addSlot') }} ({{ entry.currentCount }}/{{ entry.maxSlots }})
          </el-button>

          <!-- Regular config items -->
          <template v-else>
            <div v-if="entry.item.item_type === 6" class="cfg-section-title">
              {{ entry.item.item_name }}
            </div>

            <div v-else-if="entry.item.item_type === 34" class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <div class="clock-slot-card">
                <button
                  type="button"
                  class="clock-slot-thumb"
                  :title="t('clockConfig.changeClock')"
                  @click="openClockPickerFor(entry.item)"
                >
                  <ClockPreviewImage
                    v-if="clockMetaFor(entry.item).previewUrl"
                    :src="clockMetaFor(entry.item).previewUrl"
                    :alt="clockMetaFor(entry.item).name || `#${clockMetaFor(entry.item).clockId}`"
                    :fallback-label="clockMetaFor(entry.item).clockId ? `#${clockMetaFor(entry.item).clockId}` : '—'"
                  />
                  <AstroTooThumb
                    v-else-if="clockMetaFor(entry.item).localWatchface"
                    :watchface="clockMetaFor(entry.item).localWatchface!"
                    :size="56"
                    class="clock-slot-thumb-canvas"
                  />
                  <span v-else class="clock-slot-thumb-fallback app-mono">
                    {{ clockMetaFor(entry.item).clockId ? `#${clockMetaFor(entry.item).clockId}` : '—' }}
                  </span>
                </button>
                <div class="clock-slot-main">
                  <div class="clock-slot-top">
                    <div class="clock-slot-title-wrap">
                      <span class="clock-slot-name" :title="clockMetaFor(entry.item).name">
                        {{
                          clockMetaFor(entry.item).name ||
                          (clockMetaFor(entry.item).clockId
                            ? `#${clockMetaFor(entry.item).clockId}`
                            : t('clockConfig.noClockSelected'))
                        }}
                      </span>
                      <span v-if="clockMetaFor(entry.item).clockId" class="clock-slot-id app-mono app-muted">
                        #{{ clockMetaFor(entry.item).clockId }}
                      </span>
                    </div>
                    <el-button size="small" @click="openClockPickerFor(entry.item)">
                      {{ clockMetaFor(entry.item).clockId ? t('clockConfig.changeClock') : t('clockConfig.chooseClock') }}
                    </el-button>
                  </div>
                </div>
              </div>
            </div>

            <div v-else-if="entry.item.item_type === 2" class="cfg-switch-row">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-switch
                v-model="entry.item.item_value"
                active-value="1"
                inactive-value="0"
              />
            </div>

            <div v-else-if="entry.item.item_type === 0" class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-input v-model="entry.item.item_value" clearable />
            </div>

            <div v-else-if="entry.item.item_type === 23" class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-input
                v-model="entry.item.item_value"
                type="textarea"
                :rows="3"
                :placeholder="t('clockConfig.placeholderGeneric')"
              />
            </div>

            <div v-else-if="entry.item.item_type === 7" class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-select
                :model-value="entry.item.item_value"
                fit-input-width
                placement="bottom-start"
                @change="(v: string) => onSelectionChange(entry.item, v)"
              >
                <el-option
                  v-for="(sid, sidx) in entry.item.selection_ids"
                  :key="sid"
                  :label="entry.item.selection_names[sidx] ?? sid"
                  :value="sid"
                />
              </el-select>
            </div>

            <div v-else-if="entry.item.item_type === 41" class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-date-picker
                :model-value="unixToDate(entry.item.item_value)"
                type="date"
                style="width: 100%"
                @update:model-value="(d: Date | null) => onDateChange(entry.item, d)"
              />
            </div>

            <div v-else-if="entry.item.item_type === 8" class="cfg-field">
              <span class="cfg-label">
                {{ entry.item.item_name || entry.item.item_id }}
                <span v-if="entry.item.item_value_name && searchOptionsFor(entry.item).length === 0" class="cfg-hint">
                  ({{ entry.item.item_value_name }})
                </span>
              </span>
              <el-select
                v-if="searchOptionsFor(entry.item).length > 0"
                :model-value="entry.item.item_value"
                filterable
                allow-create
                default-first-option
                fit-input-width
                placement="bottom-start"
                :placeholder="placeholderForSearch(entry.item)"
                @change="(v: string) => onSearchSelect(entry.item, v)"
              >
                <el-option
                  v-for="opt in searchOptionsFor(entry.item)"
                  :key="opt.value"
                  :label="opt.label"
                  :value="opt.value"
                />
              </el-select>
              <el-input
                v-else
                v-model="entry.item.item_value"
                :placeholder="placeholderForSearch(entry.item)"
                clearable
              />
            </div>

            <div v-else-if="entry.item.item_type >= 1000" class="cfg-field">
              <span class="cfg-label">
                {{ entry.item.item_name === 'EngDispName' || !entry.item.item_name ? t('clockConfig.subWidget') : entry.item.item_name }}
              </span>
              <el-select
                :model-value="entry.item.item_value"
                fit-input-width
                placement="bottom-start"
                @change="(v: string) => onSubClockChange(entry.item, v)"
              >
                <el-option
                  v-if="entry.item.item_value && !(subClockOptions[entry.item.item_type] ?? []).some((o) => String(o.clock_id) === entry.item.item_value)"
                  :label="entry.item.item_value_name || `#${entry.item.item_value}`"
                  :value="entry.item.item_value"
                />
                <el-option
                  v-for="opt in subClockOptions[entry.item.item_type] ?? []"
                  :key="opt.clock_id"
                  :label="opt.name"
                  :value="String(opt.clock_id)"
                >
                  <span class="sub-option">
                    <span v-if="opt.preview_url" class="sub-option-thumb">
                      <ClockPreviewImage :src="opt.preview_url" :alt="opt.name" />
                    </span>
                    <span class="sub-option-name">{{ opt.name }}</span>
                  </span>
                </el-option>
              </el-select>

              <div
                v-if="subClockIdOf(entry.item) > 0 && (subConfigLoading[subClockIdOf(entry.item)] || visibleSubItems(subClockIdOf(entry.item)).length > 0)"
                v-loading="subConfigLoading[subClockIdOf(entry.item)]"
                class="sub-config-box"
              >
                <div class="sub-config-head">{{ t('clockConfig.subSettings') }}</div>
                <div
                  v-for="(sub, sidx) in visibleSubItems(subClockIdOf(entry.item))"
                  :key="`${sub.item_type}-${sub.item_id}-${sidx}`"
                  class="cfg-block"
                >
                  <div v-if="sub.item_type === 6" class="cfg-section-title small">
                    {{ sub.item_name }}
                  </div>
                  <div v-else-if="sub.item_type === 34" class="cfg-field">
                    <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                    <div class="clock-slot-card compact">
                      <button
                        type="button"
                        class="clock-slot-thumb compact"
                        :title="t('clockConfig.changeClock')"
                        @click="openClockPickerFor(sub)"
                      >
                        <ClockPreviewImage
                          v-if="clockMetaFor(sub).previewUrl"
                          :src="clockMetaFor(sub).previewUrl"
                          :alt="clockMetaFor(sub).name || `#${clockMetaFor(sub).clockId}`"
                          :fallback-label="clockMetaFor(sub).clockId ? `#${clockMetaFor(sub).clockId}` : '—'"
                        />
                        <AstroTooThumb
                          v-else-if="clockMetaFor(sub).localWatchface"
                          :watchface="clockMetaFor(sub).localWatchface!"
                          :size="42"
                          class="clock-slot-thumb-canvas"
                        />
                        <span v-else class="clock-slot-thumb-fallback app-mono">
                          {{ clockMetaFor(sub).clockId ? `#${clockMetaFor(sub).clockId}` : '—' }}
                        </span>
                      </button>
                      <div class="clock-slot-main">
                        <div class="clock-slot-top">
                          <div class="clock-slot-title-wrap">
                            <span class="clock-slot-name" :title="clockMetaFor(sub).name">
                              {{
                                clockMetaFor(sub).name ||
                                (clockMetaFor(sub).clockId
                                  ? `#${clockMetaFor(sub).clockId}`
                                  : t('clockConfig.noClockSelected'))
                              }}
                            </span>
                            <span v-if="clockMetaFor(sub).clockId" class="clock-slot-id app-mono app-muted">
                              #{{ clockMetaFor(sub).clockId }}
                            </span>
                          </div>
                          <el-button size="small" @click="openClockPickerFor(sub)">
                            {{ clockMetaFor(sub).clockId ? t('clockConfig.changeClock') : t('clockConfig.chooseClock') }}
                          </el-button>
                        </div>
                      </div>
                    </div>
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
                  <div v-else-if="sub.item_type === 23" class="cfg-field">
                    <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                    <el-input
                      v-model="sub.item_value"
                      type="textarea"
                      :rows="3"
                      :placeholder="t('clockConfig.placeholderGeneric')"
                    />
                  </div>
                  <div v-else-if="sub.item_type === 0" class="cfg-field">
                    <span class="cfg-label">{{ sub.item_name || sub.item_id }}</span>
                    <el-input v-model="sub.item_value" clearable />
                  </div>
                </div>
              </div>
            </div>

            <el-alert
              v-else-if="entry.item.item_type === 104 || entry.item.item_type === 122"
              :title="t('clockConfig.appOnlyLogin')"
              type="info"
              :closable="false"
              show-icon
            />

            <div v-else class="cfg-field">
              <span class="cfg-label">{{ entry.item.item_name || entry.item.item_id }}</span>
              <el-input v-model="entry.item.item_value" />
            </div>
          </template>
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
          {{ applyOnDevice ? t('clockConfig.saveAndApply') : t('clockConfig.save') }}
        </el-button>
      </div>
    </template>
  </el-drawer>

  <ClockPickerDialog
    v-model="pickerOpen"
    :device="device"
    :device-ip="deviceIp"
    :selected-clock-id="pickerSelectedClockId"
    :exclude-clock-ids="[clockId]"
    @select="onClockPicked"
  />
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
  overflow: hidden;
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

.clock-slot-card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px;
  border-radius: var(--app-radius-sm);
  border: 1px solid var(--el-border-color-light);
  background: var(--el-fill-color-lighter);
  transition: border-color 0.15s;
}

.clock-slot-card:hover {
  border-color: var(--el-border-color);
}

.clock-slot-card.compact {
  padding: 8px;
  gap: 10px;
  background: var(--el-bg-color);
}

.clock-slot-thumb {
  width: 56px;
  height: 56px;
  padding: 0;
  border: none;
  border-radius: 10px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  color: rgba(255, 255, 255, 0.65);
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  cursor: pointer;
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08);
  transition: transform 0.15s, box-shadow 0.15s;
}

.clock-slot-thumb.compact {
  width: 42px;
  height: 42px;
  border-radius: 8px;
}

.clock-slot-thumb:hover {
  transform: scale(1.03);
  box-shadow: 0 0 0 2px var(--el-color-primary-light-5);
}

.clock-slot-thumb-canvas {
  display: block;
  width: 100% !important;
  height: 100% !important;
  object-fit: cover;
  border-radius: 0 !important;
}

.clock-slot-thumb-fallback {
  font-size: 11px;
  padding: 0 4px;
  text-align: center;
}

.clock-slot-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.clock-slot-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.clock-slot-title-wrap {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.clock-slot-index {
  flex-shrink: 0;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
}

.clock-slot-name {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--el-text-color-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.clock-slot-id {
  font-size: 11.5px;
  flex-shrink: 0;
}

.clock-slot-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.slot-remove-btn:hover {
  color: var(--el-color-danger);
  background: var(--el-color-danger-light-9);
}

.clock-slot-time-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.clock-slot-time-label {
  font-size: 12px;
  white-space: nowrap;
}

.clock-slot-time-select {
  width: 118px !important;
  flex-shrink: 0;
}

.slot-add-btn {
  width: 100%;
  border-style: dashed;
}
</style>
