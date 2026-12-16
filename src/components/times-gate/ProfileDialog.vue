<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { Close } from '@element-plus/icons-vue';
import { invoke } from '@tauri-apps/api/core';

import type { ScreenProfile } from '../../types/profile';
import {
  AMBIENT_EFFECTS,
  DEFAULT_AMBIENT_LIGHT,
  effectUsesColor,
  getAmbientLight,
  type AmbientLight,
} from '../../utils/ambientLight';

const props = defineProps<{
  modelValue: boolean;
  deviceIp: string;
  profile: ScreenProfile | null;
}>();

const emit = defineEmits<{
  'update:modelValue': [visible: boolean];
  save: [payload: {
    name: string;
    brightness: number | null;
    ambientLight: AmbientLight | null;
    hotkey: string | null;
  }];
}>();

const { t } = useI18n();

const isEditing = computed(() => props.profile !== null);

const name = ref('');
const includeBrightness = ref(false);
const brightness = ref(70);
const liveBrightness = ref<number | null>(null);
const includeAmbientLight = ref(false);
const savedAmbientLight = ref<AmbientLight | null>(null);
const currentAmbientLight = ref<AmbientLight | null>(null);
const hotkey = ref('');
const hotkeyNeedsModifier = ref(false);

const visible = computed({
  get: () => props.modelValue,
  set: (value: boolean) => emit('update:modelValue', value),
});

function ambientSummary(light: AmbientLight | null): string {
  if (!light) return t('profiles.ambientNone');
  if (!light.on) return t('profiles.ambientOff');
  const eff = AMBIENT_EFFECTS[light.effect];
  const effectLabel = eff ? t(`ambientLight.effects.${eff.name}`) : `#${light.effect}`;
  return `${effectLabel} · ${light.brightness}%`;
}

function ambientSwatchColor(light: AmbientLight | null): string | null {
  if (!light || !light.on) return null;
  return effectUsesColor(light.effect) ? light.color : null;
}

watch(
  () => [props.modelValue, props.profile, props.deviceIp] as const,
  async ([open, profile, ip]) => {
    if (!open) return;
    hotkeyNeedsModifier.value = false;
    currentAmbientLight.value = getAmbientLight(ip);
    liveBrightness.value = null;

    if (profile) {
      name.value = profile.name;
      includeBrightness.value = typeof profile.brightness === 'number';
      brightness.value = typeof profile.brightness === 'number' ? profile.brightness : 70;
      includeAmbientLight.value = !!profile.ambientLight;
      savedAmbientLight.value = profile.ambientLight
        ? { ...profile.ambientLight }
        : currentAmbientLight.value
          ? { ...currentAmbientLight.value }
          : { ...DEFAULT_AMBIENT_LIGHT };
      hotkey.value = profile.hotkey ?? '';
    } else {
      name.value = '';
      includeBrightness.value = false;
      brightness.value = 70;
      includeAmbientLight.value = false;
      savedAmbientLight.value = currentAmbientLight.value
        ? { ...currentAmbientLight.value }
        : { ...DEFAULT_AMBIENT_LIGHT };
      hotkey.value = '';
    }

    // Best-effort read of the device's current brightness so "Current"
    // pre-fills the real value when LocalToken is set.
    if (ip) {
      try {
        const info = await invoke<{ brightness?: number }>('get_device_info', { ipAddress: ip });
        if (typeof info?.brightness === 'number') {
          liveBrightness.value = info.brightness;
          if (!profile && !includeBrightness.value) {
            brightness.value = info.brightness;
          }
        }
      } catch {
        // Without a LocalToken or when offline, keep the default slider value.
      }
    }
  },
  { immediate: true },
);

function captureCurrentBrightness() {
  if (liveBrightness.value === null) return;
  brightness.value = liveBrightness.value;
  includeBrightness.value = true;
}

function captureCurrentAmbient() {
  if (!currentAmbientLight.value) return;
  savedAmbientLight.value = { ...currentAmbientLight.value };
  includeAmbientLight.value = true;
}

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
    brightness: includeBrightness.value ? brightness.value : null,
    ambientLight: includeAmbientLight.value && savedAmbientLight.value ? { ...savedAmbientLight.value } : null,
    hotkey: hotkey.value.trim() || null,
  });
  visible.value = false;
}
</script>

<template>
  <el-dialog
    v-model="visible"
    :title="isEditing ? t('profiles.editTitle') : t('profiles.createTitle')"
    width="460px"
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
        <div v-if="!isEditing" class="field-hint app-muted">
          {{ t('profiles.screensHowItWorks') }}
        </div>
      </div>

      <!-- 2. Optional device settings (brightness & RGB ambient light) -->
      <div class="section-box">
        <div class="section-title">{{ t('profiles.extraSection') }}</div>

        <div class="field">
          <div class="field-row">
            <div>
              <div class="field-label">{{ t('profiles.brightnessLabel') }}</div>
              <div class="field-hint app-muted">
                {{ includeBrightness ? t('profiles.brightnessSetHint') : t('profiles.brightnessKeepHint') }}
              </div>
            </div>
            <div class="field-row-controls">
              <el-button
                v-if="includeBrightness && liveBrightness !== null"
                size="small"
                text
                type="primary"
                :class="{ 'is-hidden': liveBrightness === brightness }"
                :tabindex="liveBrightness === brightness ? -1 : 0"
                @click="captureCurrentBrightness"
              >
                {{ t('profiles.useCurrent', { value: `${liveBrightness}%` }) }}
              </el-button>
              <el-switch v-model="includeBrightness" />
            </div>
          </div>
          <div v-if="includeBrightness" class="slider-row">
            <el-slider v-model="brightness" :min="0" :max="100" />
            <span class="slider-value app-mono">{{ brightness }}%</span>
          </div>
        </div>

        <div class="divider" />

        <div class="field">
          <div class="field-row">
            <div>
              <div class="field-label">{{ t('profiles.ambientLabel') }}</div>
              <div class="field-hint app-muted">
                {{ includeAmbientLight ? t('profiles.ambientSetHint') : t('profiles.ambientKeepHint') }}
              </div>
            </div>
            <el-switch v-model="includeAmbientLight" :disabled="!currentAmbientLight && !props.profile?.ambientLight" />
          </div>

          <div v-if="includeAmbientLight && savedAmbientLight" class="ambient-summary-row">
            <span class="ambient-pill">
              <span
                v-if="ambientSwatchColor(savedAmbientLight)"
                class="color-dot"
                :style="{ background: ambientSwatchColor(savedAmbientLight)! }"
              />
              {{ ambientSummary(savedAmbientLight) }}
            </span>
            <el-button
              v-if="currentAmbientLight"
              size="small"
              text
              type="primary"
              @click="captureCurrentAmbient"
            >
              {{ t('profiles.captureCurrentAmbient') }}
            </el-button>
          </div>
          <div v-else-if="!currentAmbientLight && !props.profile?.ambientLight" class="field-hint app-muted">
            {{ t('profiles.ambientNotConfigured') }}
          </div>
        </div>
      </div>

      <!-- 3. Global hotkey -->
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

.field-row-controls {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.field-row-controls .is-hidden {
  visibility: hidden;
  pointer-events: none;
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
  gap: 12px;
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

.ambient-summary-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.ambient-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border-radius: 6px;
  background: var(--el-bg-color);
  border: 1px solid var(--el-border-color-light);
  font-size: 12.5px;
  color: var(--el-text-color-regular);
}

.color-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  border: 1px solid rgba(128, 128, 128, 0.35);
  flex-shrink: 0;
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
