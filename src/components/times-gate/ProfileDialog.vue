<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { Close, Odometer, Picture } from '@element-plus/icons-vue';

import { loadPcMonitorSettings } from '../../composables/usePcMonitorSend';
import { readCurrentScreenConfigs } from '../../composables/useScreenProfiles';
import type { ScreenProfile } from '../../types/profile';
import type { ScreenConfigs } from '../../types/screen';

const SCREEN_COUNT = 5;

const props = defineProps<{
  modelValue: boolean;
  deviceIp: string;
  profile: ScreenProfile | null;
}>();

const emit = defineEmits<{
  'update:modelValue': [visible: boolean];
  save: [payload: {
    name: string;
    copyCurrentScreens: boolean;
    brightness: number | null;
    pcMonitorEnabled: boolean | null;
    pcMonitorScreen: number | null;
    hotkey: string | null;
  }];
}>();

const { t } = useI18n();

const isEditing = computed(() => props.profile !== null);

const name = ref('');
const screenSource = ref<'current' | 'empty'>('current');
const changeBrightness = ref(false);
const brightness = ref(70);
const pcMonitorMode = ref<'keep' | 'on' | 'off'>('keep');
const pcMonitorScreen = ref(0);
const hotkey = ref('');
const hotkeyNeedsModifier = ref(false);
const currentScreensSnapshot = ref<ScreenConfigs>({});

const visible = computed({
  get: () => props.modelValue,
  set: (value: boolean) => emit('update:modelValue', value),
});

const screenOptions = computed(() =>
  Array.from({ length: SCREEN_COUNT }, (_, i) => ({
    value: i,
    label: t('screenManager.screenN', { n: i + 1 }),
  })),
);

/** The 5 screens that this profile will hold (for the mini-summary strip). */
const previewScreens = computed(() => {
  const source: ScreenConfigs = props.profile
    ? props.profile.screens
    : screenSource.value === 'current'
      ? currentScreensSnapshot.value
      : {};
  return Array.from({ length: SCREEN_COUNT }, (_, i) => {
    const cfg = source[i];
    const hasContent = !!(cfg && (cfg.image || (cfg.texts && cfg.texts.length > 0)));
    const isPcMonitor = pcMonitorMode.value === 'on' && pcMonitorScreen.value === i;
    return { index: i, hasContent, isPcMonitor };
  });
});

watch(
  () => [props.modelValue, props.profile, props.deviceIp] as const,
  ([open, profile, ip]) => {
    if (!open) return;
    hotkeyNeedsModifier.value = false;
    currentScreensSnapshot.value = readCurrentScreenConfigs(ip);
    const savedPc = loadPcMonitorSettings(ip);
    const defaultPcScreen = savedPc?.lcdIndex ?? 0;

    if (profile) {
      name.value = profile.name;
      screenSource.value = 'current';
      changeBrightness.value = typeof profile.brightness === 'number';
      brightness.value = typeof profile.brightness === 'number' ? profile.brightness : 70;
      pcMonitorMode.value =
        profile.pcMonitorEnabled === true ? 'on' : profile.pcMonitorEnabled === false ? 'off' : 'keep';
      pcMonitorScreen.value = typeof profile.pcMonitorScreen === 'number' ? profile.pcMonitorScreen : defaultPcScreen;
      hotkey.value = profile.hotkey ?? '';
    } else {
      name.value = '';
      screenSource.value = 'current';
      changeBrightness.value = false;
      brightness.value = 70;
      pcMonitorMode.value = 'keep';
      pcMonitorScreen.value = defaultPcScreen;
      hotkey.value = '';
    }
  },
  { immediate: true },
);

const MODIFIER_CODES = new Set([
  'ControlLeft', 'ControlRight',
  'AltLeft', 'AltRight',
  'ShiftLeft', 'ShiftRight',
  'MetaLeft', 'MetaRight',
]);

const SPECIAL_CODES: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  Tab: 'Tab',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Insert: 'Insert',
  Minus: 'Minus',
  Equal: 'Equal',
  BracketLeft: 'BracketLeft',
  BracketRight: 'BracketRight',
  Backslash: 'Backslash',
  Semicolon: 'Semicolon',
  Quote: 'Quote',
  Comma: 'Comma',
  Period: 'Period',
  Slash: 'Slash',
  Backquote: 'Backquote',
};

/** Maps a physical KeyboardEvent.code to a `global-hotkey` key token. */
function codeToHotkeyKey(code: string): string | null {
  if (/^Key([A-Z])$/.test(code)) return code.slice(3);
  if (/^Digit([0-9])$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  if (/^Numpad[0-9]$/.test(code)) return code;
  return SPECIAL_CODES[code] ?? null;
}

function handleHotkeyKeydown(event: Event | KeyboardEvent) {
  if (!(event instanceof KeyboardEvent)) return;
  if (event.code === 'Escape') return;
  event.preventDefault();
  event.stopPropagation();

  if (
    (event.code === 'Backspace' || event.code === 'Delete') &&
    !event.ctrlKey &&
    !event.altKey &&
    !event.shiftKey &&
    !event.metaKey
  ) {
    hotkey.value = '';
    hotkeyNeedsModifier.value = false;
    return;
  }

  if (MODIFIER_CODES.has(event.code)) return;

  const key = codeToHotkeyKey(event.code);
  if (!key) return;

  const parts: string[] = [];
  if (event.ctrlKey) parts.push('Ctrl');
  if (event.altKey) parts.push('Alt');
  if (event.shiftKey) parts.push('Shift');
  if (event.metaKey) parts.push('Super');

  const isFunctionKey = /^F([1-9]|1[0-9]|2[0-4])$/.test(key);
  if (parts.length === 0 && !isFunctionKey) {
    hotkeyNeedsModifier.value = true;
    return;
  }

  hotkeyNeedsModifier.value = false;
  parts.push(key);
  hotkey.value = parts.join('+');
}

const canSave = computed(() => name.value.trim().length > 0);

function handleSave() {
  if (!canSave.value) return;
  emit('save', {
    name: name.value.trim(),
    copyCurrentScreens: screenSource.value === 'current',
    brightness: changeBrightness.value ? brightness.value : null,
    pcMonitorEnabled: pcMonitorMode.value === 'on' ? true : pcMonitorMode.value === 'off' ? false : null,
    pcMonitorScreen: pcMonitorMode.value === 'on' ? pcMonitorScreen.value : null,
    hotkey: hotkey.value.trim() || null,
  });
  visible.value = false;
}
</script>

<template>
  <el-dialog
    v-model="visible"
    :title="isEditing ? t('profiles.editTitle') : t('profiles.createTitle')"
    width="500px"
    align-center
    destroy-on-close
  >
    <div class="profile-form">
      <!-- 1. Name -->
      <div class="field">
        <label class="field-label">{{ t('profiles.nameLabel') }}</label>
        <el-input
          v-model="name"
          :placeholder="t('profiles.namePlaceholder')"
          maxlength="40"
          autofocus
          @keyup.enter="handleSave"
        />
      </div>

      <!-- 2. Screens in this profile -->
      <div class="section-box">
        <div class="section-head">
          <span class="field-label">{{ t('profiles.screensSection') }}</span>
          <el-segmented
            v-if="!isEditing"
            v-model="screenSource"
            size="small"
            :options="[
              { label: t('profiles.screensCopy'), value: 'current' },
              { label: t('profiles.screensEmpty'), value: 'empty' },
            ]"
          />
        </div>

        <div class="mini-screens">
          <div
            v-for="slot in previewScreens"
            :key="slot.index"
            class="mini-slot"
            :class="{ filled: slot.hasContent, pc: slot.isPcMonitor }"
          >
            <span class="mini-slot-num">{{ slot.index + 1 }}</span>
            <span class="mini-slot-state">
              <template v-if="slot.isPcMonitor">
                <el-icon><Odometer /></el-icon>
                PC
              </template>
              <template v-else-if="slot.hasContent">
                <el-icon><Picture /></el-icon>
                {{ t('profiles.slotCustom') }}
              </template>
              <template v-else>
                {{ t('profiles.slotDial') }}
              </template>
            </span>
          </div>
        </div>

        <div class="field-hint app-muted">{{ t('profiles.screensHowItWorks') }}</div>
      </div>

      <!-- 3. Optional device actions on switch -->
      <div class="section-box">
        <div class="section-title">{{ t('profiles.extraSection') }}</div>

        <div class="field">
          <div class="field-row">
            <div>
              <div class="field-label">{{ t('profiles.brightnessLabel') }}</div>
              <div class="field-hint app-muted">
                {{ changeBrightness ? t('profiles.brightnessSetHint') : t('profiles.brightnessKeepHint') }}
              </div>
            </div>
            <el-switch v-model="changeBrightness" />
          </div>
          <div v-if="changeBrightness" class="slider-row">
            <el-slider v-model="brightness" :min="0" :max="100" />
            <span class="slider-value app-mono">{{ brightness }}%</span>
          </div>
        </div>

        <div class="divider" />

        <div class="field">
          <div>
            <div class="field-label">{{ t('profiles.pcMonitorLabel') }}</div>
            <div class="field-hint app-muted">{{ t('profiles.pcMonitorDesc') }}</div>
          </div>

          <el-segmented
            v-model="pcMonitorMode"
            :options="[
              { label: t('profiles.pcMonitorKeep'), value: 'keep' },
              { label: t('profiles.pcMonitorOn'), value: 'on' },
              { label: t('profiles.pcMonitorOff'), value: 'off' },
            ]"
          />

          <div v-if="pcMonitorMode === 'on'" class="pc-screen-row">
            <span class="pc-screen-label">{{ t('profiles.pcMonitorScreenLabel') }}</span>
            <el-select v-model="pcMonitorScreen" size="small" class="pc-screen-select">
              <el-option
                v-for="opt in screenOptions"
                :key="opt.value"
                :label="opt.label"
                :value="opt.value"
              />
            </el-select>
          </div>
        </div>
      </div>

      <!-- 4. Global hotkey -->
      <div class="field">
        <label class="field-label">{{ t('profiles.hotkeyLabel') }}</label>
        <div class="hotkey-row">
          <el-input
            :model-value="hotkey"
            readonly
            :placeholder="t('profiles.hotkeyPlaceholder')"
            class="hotkey-input"
            @keydown="handleHotkeyKeydown"
          />
          <el-button
            v-if="hotkey"
            :icon="Close"
            circle
            :title="t('profiles.hotkeyClear')"
            @click="hotkey = ''; hotkeyNeedsModifier = false"
          />
        </div>
        <div v-if="hotkeyNeedsModifier" class="field-warn">
          {{ t('profiles.hotkeyNeedsModifier') }}
        </div>
        <div v-else class="field-hint app-muted">
          {{ t('profiles.hotkeyHint') }}
        </div>
      </div>
    </div>

    <template #footer>
      <el-button @click="visible = false">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :disabled="!canSave" @click="handleSave">
        {{ isEditing ? t('profiles.saveButton') : t('profiles.createButton') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.profile-form {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.section-box {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border-radius: var(--app-radius-sm);
  border: 1px solid var(--el-border-color-light);
  background: var(--el-fill-color-lighter);
}

.section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}

.section-title {
  font-size: 11.5px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--el-text-color-secondary);
}

.divider {
  height: 1px;
  background: var(--el-border-color-lighter);
}

.mini-screens {
  display: grid;
  grid-template-columns: repeat(5, 1fr);
  gap: 6px;
}

.mini-slot {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 3px;
  padding: 6px 4px;
  border-radius: 6px;
  border: 1px dashed var(--el-border-color);
  background: var(--el-bg-color);
  color: var(--el-text-color-secondary);
  font-size: 11px;
}

.mini-slot.filled {
  border-style: solid;
  border-color: var(--el-color-primary-light-5);
  color: var(--el-text-color-primary);
}

.mini-slot.pc {
  border-style: solid;
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
}

.mini-slot-num {
  font-weight: 600;
  font-size: 11.5px;
}

.mini-slot-state {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  font-size: 10.5px;
  white-space: nowrap;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.field-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.field-label {
  font-size: 13px;
  font-weight: 500;
  color: var(--el-text-color-primary);
}

.field-hint {
  font-size: 12px;
  line-height: 1.4;
}

.field-warn {
  font-size: 12px;
  line-height: 1.4;
  color: var(--el-color-warning);
}

.slider-row {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 0 4px;
}

.slider-row :deep(.el-slider) {
  flex: 1;
}

.slider-value {
  min-width: 38px;
  text-align: right;
  font-size: 13px;
  color: var(--el-text-color-secondary);
}

.pc-screen-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-top: 2px;
}

.pc-screen-label {
  font-size: 12.5px;
  color: var(--el-text-color-regular);
}

.pc-screen-select {
  width: 150px;
}

.hotkey-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.hotkey-input {
  flex: 1;
}

.hotkey-input :deep(input) {
  cursor: pointer;
  font-family: var(--app-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
}
</style>
