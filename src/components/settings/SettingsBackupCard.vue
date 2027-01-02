<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Download, FolderOpened } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import { getPcMonitorStatus, stopPcMonitor } from '../../api/system';
import { loadPcMonitorSettings } from '../../composables/usePcMonitorSend';
import {
  applyBackup,
  BackupError,
  exportBackup,
  hasLocalTokens,
  readBackup,
  type BackupPreview,
} from '../../utils/backup';

const { t, locale } = useI18n();

const exporting = ref(false);
const readingBackup = ref(false);
const importing = ref(false);
const tokensDialogVisible = ref(false);
const preview = ref<BackupPreview | null>(null);
const importError = ref('');

const previewVisible = computed({
  get: () => preview.value !== null,
  set: (value: boolean) => {
    if (!value && !importing.value) preview.value = null;
  },
});

const appItems = computed(() => {
  const current = preview.value;
  if (!current) return [];
  const { storage, close_to_tray } = current.file;
  const items: string[] = [];
  if ('known_devices' in storage || 'device_ips' in storage) items.push(t('appSettings.backup.appItems.devices'));
  if ('divoom-monitor-theme' in storage) items.push(t('appSettings.backup.appItems.theme'));
  if ('app_locale' in storage) items.push(t('appSettings.backup.appItems.language'));
  if ('assistant_mascots' in storage) items.push(t('appSettings.backup.appItems.assistants'));
  if (close_to_tray !== null) items.push(t('appSettings.backup.appItems.closeToTray'));
  return items;
});

function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString(locale.value === 'ru' ? 'ru-RU' : 'en-US', {
    dateStyle: 'medium',
    timeStyle: 'short',
  });
}

function startExport() {
  importError.value = '';
  if (hasLocalTokens()) {
    tokensDialogVisible.value = true;
  } else {
    void runExport(false);
  }
}

async function runExport(withTokens: boolean) {
  tokensDialogVisible.value = false;
  let path: string | null;
  try {
    path = await save({
      defaultPath: `pixelhub-backup-${new Date().toISOString().slice(0, 10)}.zip`,
      filters: [{ name: t('appSettings.backup.fileFilter'), extensions: ['zip'] }],
    });
  } catch (err) {
    ElMessage.error(t('appSettings.backup.exportError', { error: String(err) }));
    return;
  }
  if (!path) return;

  exporting.value = true;
  try {
    const images = await exportBackup(path, withTokens);
    ElMessage.success(
      images > 0
        ? t('appSettings.backup.exportSuccessWithImages', { count: images })
        : t('appSettings.backup.exportSuccess'),
    );
  } catch (err) {
    ElMessage.error(t('appSettings.backup.exportError', { error: String(err) }));
  } finally {
    exporting.value = false;
  }
}

async function startImport() {
  importError.value = '';
  let selected: string | string[] | null;
  try {
    selected = await open({
      multiple: false,
      filters: [{ name: t('appSettings.backup.fileFilter'), extensions: ['zip'] }],
    });
  } catch (err) {
    importError.value = t('appSettings.backup.errorRead', { error: String(err) });
    return;
  }
  if (typeof selected !== 'string') return;

  readingBackup.value = true;
  try {
    preview.value = await readBackup(selected);
  } catch (err) {
    if (err instanceof BackupError) {
      importError.value =
        err.code === 'newer_version'
          ? t('appSettings.backup.errorNewerVersion')
          : t('appSettings.backup.errorNotBackup');
    } else {
      importError.value = t('appSettings.backup.errorRead', { error: String(err) });
    }
  } finally {
    readingBackup.value = false;
  }
}

async function stopObsoletePcMonitors() {
  try {
    const status = await getPcMonitorStatus();
    for (const [ip, entry] of Object.entries(status)) {
      if (entry.running && !loadPcMonitorSettings(ip)?.enabled) {
        await stopPcMonitor(ip);
      }
    }
  } catch {
    // Non-fatal: the window reloads right after.
  }
}

async function confirmImport() {
  if (!preview.value || importing.value) return;
  importing.value = true;
  try {
    await applyBackup(preview.value);
    await stopObsoletePcMonitors();
    window.location.reload();
  } catch (err) {
    ElMessage.error(t('appSettings.backup.errorApply', { error: String(err) }));
    importing.value = false;
  }
}
</script>

<template>
  <section class="app-card">
    <div class="app-card-header">
      <span class="app-card-title">{{ t('appSettings.backup.title') }}</span>
    </div>
    <div class="app-card-body">
      <SettingRow
        :icon="Download"
        :title="t('appSettings.backup.exportTitle')"
        :description="t('appSettings.backup.exportDescription')"
      >
        <el-button :loading="exporting" :disabled="readingBackup || importing" @click="startExport">
          {{ t('appSettings.backup.exportButton') }}
        </el-button>
      </SettingRow>

      <SettingRow
        :icon="FolderOpened"
        :title="t('appSettings.backup.importTitle')"
        :description="t('appSettings.backup.importDescription')"
      >
        <el-button :loading="readingBackup" :disabled="exporting || importing" @click="startImport">
          {{ t('appSettings.backup.importButton') }}
        </el-button>
      </SettingRow>

      <el-alert
        v-if="importError"
        :title="importError"
        type="error"
        show-icon
        class="backup-alert"
        @close="importError = ''"
      />
    </div>
  </section>

  <el-dialog
    v-model="tokensDialogVisible"
    :title="t('appSettings.backup.tokensDialogTitle')"
    width="440px"
    align-center
  >
    <p class="dialog-copy">{{ t('appSettings.backup.tokensDialogBody') }}</p>
    <template #footer>
      <el-button @click="tokensDialogVisible = false">{{ t('common.cancel') }}</el-button>
      <el-button @click="runExport(false)">{{ t('appSettings.backup.exportWithoutTokens') }}</el-button>
      <el-button type="primary" @click="runExport(true)">{{ t('appSettings.backup.exportWithTokens') }}</el-button>
    </template>
  </el-dialog>

  <el-dialog
    v-model="previewVisible"
    :title="t('appSettings.backup.previewTitle')"
    width="520px"
    align-center
    :close-on-click-modal="!importing"
    :close-on-press-escape="!importing"
    :show-close="!importing"
  >
    <div v-if="preview" class="preview-body">
      <div class="preview-meta">
        <span>{{ t('appSettings.backup.createdAt', { date: formatDate(preview.file.created_at) }) }}</span>
        <span v-if="preview.file.app_version" class="app-mono">v{{ preview.file.app_version }}</span>
      </div>

      <el-alert
        v-if="preview.missingImages > 0"
        :title="t('appSettings.backup.missingImagesWarning', { count: preview.missingImages })"
        type="warning"
        show-icon
        :closable="false"
      />

      <el-alert
        v-if="!preview.hasTokens"
        :title="t('appSettings.backup.noTokensNote')"
        type="info"
        show-icon
        :closable="false"
      />

      <div v-if="appItems.length > 0" class="preview-section">
        <div class="app-section-label">{{ t('appSettings.backup.appSettingsHeading') }}</div>
        <div class="tag-list">
          <el-tag v-for="item in appItems" :key="item" size="small" effect="plain">{{ item }}</el-tag>
        </div>
      </div>

      <div v-if="preview.devices.length > 0" class="preview-section">
        <div class="app-section-label">{{ t('appSettings.backup.devicesHeading') }}</div>
        <div class="device-list">
          <div v-for="d in preview.devices" :key="d.device" class="device-item">
            <div class="device-head">
              <div class="device-name">
                <strong v-if="d.name">{{ d.name }}</strong>
                <span class="app-mono device-ip">{{ d.device }}</span>
              </div>
              <el-tag :type="d.replaces ? 'warning' : 'info'" size="small" effect="light" round>
                {{ d.replaces ? t('appSettings.backup.replacesExisting') : t('appSettings.backup.newDevice') }}
              </el-tag>
            </div>
            <div class="tag-list">
              <el-tag v-for="item in d.items" :key="item" size="small" type="info" effect="plain">
                {{ t(`appSettings.backup.items.${item}`) }}
              </el-tag>
            </div>
          </div>
        </div>
      </div>

      <div v-if="preview.images > 0" class="preview-images">
        {{ t('appSettings.backup.imagesCount', { count: preview.images }) }}
      </div>

      <p class="app-muted preview-note">{{ t('appSettings.backup.reloadNote') }}</p>
    </div>

    <template #footer>
      <el-button :disabled="importing" @click="preview = null">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :loading="importing" @click="confirmImport">
        {{ t('appSettings.backup.restoreButton') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.backup-alert {
  margin-top: 8px;
}

.dialog-copy {
  margin: 0;
  font-size: 13.5px;
  line-height: 1.5;
  color: var(--el-text-color-regular);
}

.preview-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.preview-meta {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  font-size: 12.5px;
  color: var(--el-text-color-secondary);
}

.preview-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.device-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  max-height: 240px;
  overflow-y: auto;
}

.device-item {
  padding: 10px 12px;
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.device-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
}

.device-name {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.device-ip {
  font-size: 12px;
  color: var(--el-text-color-secondary);
}

.tag-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.preview-images {
  font-size: 13px;
  color: var(--el-text-color-regular);
}

.preview-note {
  margin: 0;
  font-size: 12.5px;
}
</style>
