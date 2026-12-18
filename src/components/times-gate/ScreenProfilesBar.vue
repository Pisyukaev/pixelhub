<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage, ElMessageBox } from 'element-plus';
import { Plus, Edit, Delete, Check, Sunny, Odometer } from '@element-plus/icons-vue';

import ProfileDialog from './ProfileDialog.vue';
import {
  applyProfile,
  applyProfileDeviceSettings,
  createProfile,
  deleteProfile,
  hotkeyErrors,
  loadDeviceProfiles,
  profilesRevision,
  switchingProfileIps,
  updateProfile,
} from '../../composables/useScreenProfiles';
import type { ScreenProfile } from '../../types/profile';
import { effectUsesColor, type AmbientLight } from '../../utils/ambientLight';

const props = defineProps<{
  deviceIp: string;
}>();

const { t } = useI18n();

const store = computed(() => {
  void profilesRevision.value;
  return loadDeviceProfiles(props.deviceIp);
});

const isSwitching = computed(() => !!switchingProfileIps.value[props.deviceIp]);

const activeProfile = computed(() =>
  store.value.profiles.find((p) => p.id === store.value.activeId) ?? null,
);

const deviceHotkeyErrors = computed(() =>
  hotkeyErrors.value.filter((e) => e.device_ip === props.deviceIp),
);

const dialogVisible = ref(false);
const editingProfile = ref<ScreenProfile | null>(null);

function openCreate() {
  editingProfile.value = null;
  dialogVisible.value = true;
}

function openEdit(profile: ScreenProfile) {
  editingProfile.value = profile;
  dialogVisible.value = true;
}

function ambientDotColor(light: AmbientLight): string | null {
  if (!light.on) return null;
  return effectUsesColor(light.effect) ? light.color : 'linear-gradient(135deg, #f472b6, #60a5fa, #34d399)';
}

async function handleDialogSave(payload: {
  name: string;
  brightness: number | null;
  ambientLight: AmbientLight | null;
  hotkey: string | null;
}) {
  if (editingProfile.value) {
    const editedId = editingProfile.value.id;
    const isActive = store.value.activeId === editedId;
    updateProfile(props.deviceIp, editedId, {
      name: payload.name,
      brightness: payload.brightness,
      ambientLight: payload.ambientLight,
      hotkey: payload.hotkey,
    });
    if (isActive) {
      const ok = await applyProfileDeviceSettings(props.deviceIp, editedId);
      if (ok) ElMessage.success(t('profiles.updated', { name: payload.name }));
      else ElMessage.warning(t('profiles.switchPartial', { name: payload.name }));
    } else {
      ElMessage.success(t('profiles.updated', { name: payload.name }));
    }
  } else {
    const created = createProfile(props.deviceIp, payload);
    const ok = await applyProfileDeviceSettings(props.deviceIp, created.id);
    if (ok) ElMessage.success(t('profiles.created', { name: payload.name }));
    else ElMessage.warning(t('profiles.switchPartial', { name: payload.name }));
  }
}

async function handleSelect(profile: ScreenProfile) {
  if (isSwitching.value) return;
  const ok = await applyProfile(props.deviceIp, profile.id);
  if (ok) {
    ElMessage.success(t('profiles.switched', { name: profile.name }));
  } else {
    ElMessage.warning(t('profiles.switchPartial', { name: profile.name }));
  }
}

async function handleDelete(profile: ScreenProfile) {
  try {
    await ElMessageBox.confirm(
      t('profiles.deleteConfirm', { name: profile.name }),
      t('profiles.deleteTitle'),
      {
        confirmButtonText: t('profiles.deleteButton'),
        cancelButtonText: t('common.cancel'),
        type: 'warning',
      },
    );
  } catch {
    return;
  }
  deleteProfile(props.deviceIp, profile.id);
  ElMessage.success(t('profiles.deleted', { name: profile.name }));
}
</script>

<template>
  <section class="app-card">
    <div class="app-card-header">
      <div>
        <div class="app-card-title">{{ t('profiles.title') }}</div>
        <div class="app-muted hint">{{ t('profiles.hint') }}</div>
      </div>
      <el-button :icon="Plus" size="small" @click="openCreate">
        {{ t('profiles.newProfile') }}
      </el-button>
    </div>

    <div class="app-card-body">
      <div v-if="store.profiles.length === 0" class="app-muted empty-hint">
        {{ t('profiles.empty') }}
      </div>

      <div v-else class="profiles-list">
        <div
          v-for="profile in store.profiles"
          :key="profile.id"
          class="profile-chip"
          :class="{ active: store.activeId === profile.id, loading: isSwitching }"
          role="button"
          tabindex="0"
          @click="handleSelect(profile)"
          @keyup.enter="handleSelect(profile)"
        >
          <div class="profile-main">
            <span class="profile-name">
              <el-icon v-if="store.activeId === profile.id" class="active-icon"><Check /></el-icon>
              {{ profile.name }}
            </span>

            <div
              v-if="
                profile.pcMonitorScreen != null ||
                profile.brightness != null ||
                profile.ambientLight != null ||
                profile.hotkey
              "
              class="profile-meta"
            >
              <span v-if="profile.pcMonitorScreen != null" class="meta-badge">
                <el-icon><Odometer /></el-icon>
                {{ t('profiles.pcOnScreenShort', { n: profile.pcMonitorScreen + 1 }) }}
              </span>
              <span v-if="profile.brightness != null" class="meta-badge">
                <el-icon><Sunny /></el-icon>
                {{ profile.brightness }}%
              </span>
              <span v-if="profile.ambientLight" class="meta-badge">
                <span
                  v-if="ambientDotColor(profile.ambientLight)"
                  class="rgb-dot"
                  :style="{ background: ambientDotColor(profile.ambientLight)! }"
                />
                {{ profile.ambientLight.on ? t('profiles.rgbOnShort') : t('profiles.rgbOffShort') }}
              </span>
              <kbd v-if="profile.hotkey" class="hotkey-kbd">{{ profile.hotkey }}</kbd>
            </div>
          </div>

          <div class="profile-actions" @click.stop>
            <el-button
              text
              size="small"
              :icon="Edit"
              :title="t('profiles.editTitle')"
              @click="openEdit(profile)"
            />
            <el-button
              text
              size="small"
              type="danger"
              :icon="Delete"
              :title="t('profiles.deleteTitle')"
              @click="handleDelete(profile)"
            />
          </div>
        </div>
      </div>

      <div v-if="activeProfile" class="app-muted active-edit-note">
        {{ t('profiles.activeEditNote', { name: activeProfile.name }) }}
      </div>

      <el-alert
        v-for="err in deviceHotkeyErrors"
        :key="`${err.profile_id}-${err.shortcut}`"
        type="warning"
        show-icon
        :closable="false"
        class="hotkey-alert"
        :title="t('profiles.hotkeyError', { shortcut: err.shortcut, error: err.error })"
      />
    </div>

    <ProfileDialog v-model="dialogVisible" :device-ip="deviceIp" :profile="editingProfile" @save="handleDialogSave" />
  </section>
</template>

<style scoped>
.hint {
  font-size: 13px;
  margin-top: 2px;
}

.empty-hint {
  font-size: 13px;
}

.profiles-list {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}

.profile-chip {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px 8px 14px;
  border-radius: var(--app-radius-sm);
  border: 1px solid var(--el-border-color);
  background: var(--el-fill-color-blank);
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s;
}

.profile-chip:hover {
  border-color: var(--el-color-primary-light-3);
  background: var(--el-fill-color-light);
}

.profile-chip.active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.profile-chip.loading {
  opacity: 0.7;
  pointer-events: none;
}

.profile-main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.profile-name {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13.5px;
  font-weight: 500;
  color: var(--el-text-color-primary);
}

.active-icon {
  color: var(--el-color-primary);
}

.profile-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 11.5px;
  color: var(--el-text-color-secondary);
}

.meta-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.rgb-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  border: 1px solid rgba(128, 128, 128, 0.35);
}

.hotkey-kbd {
  padding: 1px 5px;
  border-radius: 4px;
  border: 1px solid var(--el-border-color);
  background: var(--el-fill-color-light);
  font-family: var(--app-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  font-size: 11px;
  color: var(--el-text-color-regular);
}

.profile-actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.profile-actions :deep(.el-button) {
  padding: 4px 6px;
  margin-left: 0;
}

.hotkey-alert {
  margin-top: 12px;
}

.active-edit-note {
  margin-top: 10px;
  font-size: 12px;
}
</style>
