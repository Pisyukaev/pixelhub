<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage, ElMessageBox } from 'element-plus';
import { Connection, CopyDocument, Key, Link, Monitor, Refresh, Setting } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import {
  getLocalApiStatus,
  regenerateLocalApiToken,
  updateLocalApiSettings,
} from '../../api/localApi';
import { useDevices } from '../../composables/useDevices';
import type { LocalApiStatus } from '../../types/localApi';
import { loadKnownDevices } from '../../utils/knownDevices';

const { t } = useI18n();
const { devices } = useDevices();

const status = ref<LocalApiStatus | null>(null);
const loading = ref(false);
const saving = ref(false);
const portDraft = ref(47635);
const activeCollapse = ref<string[]>([]);

const deviceOptions = computed(() => {
  const source = devices.value.length > 0 ? devices.value : loadKnownDevices();
  return source
    .filter((d): d is typeof d & { ip_address: string } => Boolean(d.ip_address))
    .map((d) => ({
      value: d.ip_address,
      label: `${d.name} (${d.ip_address})`,
    }));
});

const statusTagType = computed<'info' | 'success' | 'warning' | 'danger'>(() => {
  if (!status.value || !status.value.enabled) return 'info';
  if (status.value.error || !status.value.running) return 'danger';
  return status.value.allow_lan ? 'warning' : 'success';
});

const statusTagLabel = computed(() => {
  if (!status.value || !status.value.enabled) return t('appSettings.localApi.statusOff');
  if (status.value.error || !status.value.running) return t('appSettings.localApi.statusError');
  return status.value.allow_lan
    ? t('appSettings.localApi.statusLan', { port: status.value.port })
    : t('appSettings.localApi.statusLocal', { port: status.value.port });
});

const portChanged = computed(() => {
  return status.value !== null && portDraft.value !== status.value.port;
});

const exampleBaseUrl = computed(() => {
  if (!status.value) return 'http://127.0.0.1:47635';
  return status.value.allow_lan && status.value.lan_url
    ? status.value.lan_url
    : status.value.local_url;
});

const endpoints = computed(() => [
  { method: 'GET', path: '/status', desc: t('appSettings.localApi.epStatus') },
  { method: 'POST', path: '/screen/<1-5>/image', desc: t('appSettings.localApi.epImage') },
  { method: 'POST', path: '/screen/<1-5>/text', desc: t('appSettings.localApi.epText') },
  { method: 'POST', path: '/brightness', desc: t('appSettings.localApi.epBrightness') },
  { method: 'POST', path: '/power', desc: t('appSettings.localApi.epPower') },
  { method: 'POST', path: '/profile/<name>', desc: t('appSettings.localApi.epProfile') },
]);

const examples = computed(() => {
  const base = exampleBaseUrl.value;
  return [
    {
      label: t('appSettings.localApi.exStatus'),
      cmd: `curl -H "Authorization: Bearer <TOKEN>" ${base}/status`,
    },
    {
      label: t('appSettings.localApi.exImage'),
      cmd: `curl -X POST -H "X-Api-Key: <TOKEN>" -F "file=@image.png" ${base}/screen/1/image`,
    },
    {
      label: t('appSettings.localApi.exText'),
      cmd: `curl -X POST -H "Authorization: Bearer <TOKEN>" -H "Content-Type: application/json" -d '{"text":"CI OK","background":"#0b3d20"}' ${base}/screen/1/text`,
    },
    {
      label: t('appSettings.localApi.exBrightness'),
      cmd: `curl -X POST -H "Authorization: Bearer <TOKEN>" -H "Content-Type: application/json" -d '{"brightness":60}' ${base}/brightness`,
    },
    {
      label: t('appSettings.localApi.exProfile'),
      cmd: `curl -X POST -H "Authorization: Bearer <TOKEN>" ${base}/profile/Work`,
    },
  ];
});

function syncFromStatus(next: LocalApiStatus) {
  status.value = next;
  portDraft.value = next.port;
}

async function loadStatus() {
  loading.value = true;
  try {
    syncFromStatus(await getLocalApiStatus());
  } catch (err) {
    ElMessage.error(t('appSettings.localApi.saveError', { error: String(err) }));
  } finally {
    loading.value = false;
  }
}

async function applySettings(patch: Partial<{
  enabled: boolean;
  port: number;
  allow_lan: boolean;
  default_device_ip: string | null;
}>) {
  if (!status.value) return;
  saving.value = true;
  try {
    const next = await updateLocalApiSettings({
      enabled: patch.enabled ?? status.value.enabled,
      port: patch.port ?? status.value.port,
      allow_lan: patch.allow_lan ?? status.value.allow_lan,
      default_device_ip:
        patch.default_device_ip !== undefined
          ? patch.default_device_ip
          : status.value.default_device_ip,
    });
    syncFromStatus(next);
  } catch (err) {
    ElMessage.error(t('appSettings.localApi.saveError', { error: String(err) }));
    portDraft.value = status.value.port;
  } finally {
    saving.value = false;
  }
}

function handleApplyPort() {
  const port = Math.round(Number(portDraft.value));
  if (!Number.isFinite(port) || port < 1024 || port > 65535) {
    ElMessage.error(t('appSettings.localApi.portInvalid'));
    if (status.value) portDraft.value = status.value.port;
    return;
  }
  void applySettings({ port });
}

async function copyText(value: string, successKey: string) {
  try {
    await navigator.clipboard.writeText(value);
    ElMessage.success(t(successKey));
  } catch (err) {
    ElMessage.error(String(err));
  }
}

async function handleRegenerateToken() {
  try {
    await ElMessageBox.confirm(
      t('appSettings.localApi.regenerateConfirm'),
      t('appSettings.localApi.regenerateTitle'),
      {
        type: 'warning',
        confirmButtonText: t('appSettings.localApi.regenerate'),
        cancelButtonText: t('common.cancel'),
      },
    );
  } catch {
    return;
  }

  saving.value = true;
  try {
    syncFromStatus(await regenerateLocalApiToken());
    ElMessage.success(t('appSettings.localApi.tokenRegenerated'));
  } catch (err) {
    ElMessage.error(t('appSettings.localApi.saveError', { error: String(err) }));
  } finally {
    saving.value = false;
  }
}

onMounted(() => {
  void loadStatus();
});
</script>

<template>
  <section class="app-card">
    <div class="app-card-header">
      <span class="app-card-title">{{ t('appSettings.localApi.title') }}</span>
      <el-tag
        :type="statusTagType"
        size="small"
        effect="light"
        round
        :class="{ 'app-mono': status?.enabled && status?.running && !status?.error }"
      >
        {{ statusTagLabel }}
      </el-tag>
    </div>

    <div class="app-card-body">
      <SettingRow
        :icon="Connection"
        :title="t('appSettings.localApi.enable')"
        :description="t('appSettings.localApi.enableDesc')"
      >
        <el-switch
          :model-value="status?.enabled ?? false"
          :loading="loading || saving"
          @change="(val: string | number | boolean) => applySettings({ enabled: Boolean(val) })"
        />
      </SettingRow>

      <el-alert
        v-if="status?.error"
        :title="status.error"
        type="error"
        show-icon
        :closable="false"
        class="api-alert"
      />

      <SettingRow
        :icon="Setting"
        :title="t('appSettings.localApi.port')"
        :description="t('appSettings.localApi.portDesc')"
      >
        <div class="port-controls">
          <el-input-number
            v-model="portDraft"
            :min="1024"
            :max="65535"
            :controls="false"
            :disabled="loading || saving"
            class="port-input"
            @keyup.enter="handleApplyPort"
          />
          <el-button
            v-if="portChanged"
            type="primary"
            size="small"
            :loading="saving"
            @click="handleApplyPort"
          >
            {{ t('appSettings.localApi.apply') }}
          </el-button>
        </div>
      </SettingRow>

      <SettingRow
        :icon="Link"
        :title="t('appSettings.localApi.allowLan')"
        :description="t('appSettings.localApi.allowLanDesc')"
      >
        <el-switch
          :model-value="status?.allow_lan ?? false"
          :disabled="loading || saving"
          @change="(val: string | number | boolean) => applySettings({ allow_lan: Boolean(val) })"
        />
      </SettingRow>

      <el-alert
        v-if="status?.allow_lan"
        :title="status.lan_url
          ? t('appSettings.localApi.lanWarning', { url: status.lan_url })
          : t('appSettings.localApi.lanWarningNoIp')"
        type="warning"
        show-icon
        :closable="false"
        class="api-alert"
      />

      <SettingRow
        :icon="Monitor"
        :title="t('appSettings.localApi.defaultDevice')"
        :description="t('appSettings.localApi.defaultDeviceDesc')"
      >
        <el-select
          :model-value="status?.default_device_ip ?? ''"
          :disabled="loading || saving"
          class="device-select"
          @change="(val: string) => applySettings({ default_device_ip: val || null })"
        >
          <el-option value="" :label="t('appSettings.localApi.deviceAuto')" />
          <el-option
            v-for="opt in deviceOptions"
            :key="opt.value"
            :value="opt.value"
            :label="opt.label"
          />
        </el-select>
      </SettingRow>

      <SettingRow
        :icon="Key"
        :title="t('appSettings.localApi.token')"
        :description="t('appSettings.localApi.tokenDesc')"
        stacked
      >
        <div class="token-controls">
          <el-input
            :model-value="status?.token ?? ''"
            type="password"
            show-password
            readonly
            autocomplete="off"
            :placeholder="t('appSettings.localApi.tokenEmpty')"
            class="token-input"
          />
          <el-button
            :icon="CopyDocument"
            :disabled="!status?.token"
            @click="status?.token && copyText(status.token, 'appSettings.localApi.tokenCopied')"
          >
            {{ t('appSettings.localApi.copy') }}
          </el-button>
          <el-button
            :icon="Refresh"
            :disabled="loading || saving"
            @click="handleRegenerateToken"
          >
            {{ t('appSettings.localApi.regenerate') }}
          </el-button>
        </div>
      </SettingRow>

      <el-collapse v-model="activeCollapse" class="api-docs-collapse">
        <el-collapse-item :title="t('appSettings.localApi.docsTitle')" name="docs">
          <div class="api-docs">
            <p class="api-docs-note">{{ t('appSettings.localApi.authNote') }}</p>

            <div class="endpoint-list">
              <div v-for="ep in endpoints" :key="`${ep.method}-${ep.path}`" class="endpoint-row">
                <el-tag
                  size="small"
                  :type="ep.method === 'GET' ? 'success' : 'primary'"
                  effect="light"
                  class="method-tag"
                >
                  {{ ep.method }}
                </el-tag>
                <code class="endpoint-path">{{ ep.path }}</code>
                <span class="app-muted endpoint-desc">{{ ep.desc }}</span>
              </div>
            </div>

            <div class="example-list">
              <div v-for="ex in examples" :key="ex.label" class="example-item">
                <div class="example-head">
                  <span class="example-label">{{ ex.label }}</span>
                  <el-button
                    text
                    size="small"
                    :icon="CopyDocument"
                    @click="copyText(ex.cmd, 'appSettings.localApi.exampleCopied')"
                  >
                    {{ t('appSettings.localApi.copy') }}
                  </el-button>
                </div>
                <pre class="example-code"><code>{{ ex.cmd }}</code></pre>
              </div>
            </div>
          </div>
        </el-collapse-item>
      </el-collapse>
    </div>
  </section>
</template>

<style scoped>
.api-alert {
  margin: 4px 0 12px;
}

.api-alert + :deep(.setting-row) {
  border-top: 1px solid var(--el-border-color-lighter);
}

.port-controls {
  display: flex;
  align-items: center;
  gap: 8px;
}

.port-input {
  width: 100px;
}

.device-select {
  width: 220px;
}

.token-controls {
  display: flex;
  align-items: center;
  gap: 8px;
}

.token-input {
  flex: 1;
  min-width: 0;
}

.token-input :deep(.el-input__inner) {
  font-family: var(--app-font-mono);
  font-size: 12.5px;
}

.api-docs-collapse {
  --el-collapse-header-bg-color: transparent;
  --el-collapse-content-bg-color: transparent;
  --el-collapse-border-color: var(--el-border-color-lighter);
  margin-top: 8px;
  border-top: 1px solid var(--el-border-color-lighter);
  border-bottom: none;
}

.api-docs-collapse :deep(.el-collapse-item__header) {
  font-size: 13.5px;
  font-weight: 500;
  color: var(--el-text-color-primary);
}

.api-docs-collapse :deep(.el-collapse-item__wrap) {
  border-bottom: none;
}

.api-docs-collapse :deep(.el-collapse-item__content) {
  padding-bottom: 4px;
}

.api-docs {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.api-docs-note {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--el-text-color-secondary);
}

.endpoint-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.endpoint-row {
  display: grid;
  grid-template-columns: 52px 188px 1fr;
  align-items: baseline;
  gap: 10px;
  font-size: 12.5px;
  padding: 8px 10px;
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
}

.method-tag {
  justify-self: start;
  font-family: var(--app-font-mono);
}

.endpoint-path {
  font-family: var(--app-font-mono);
  font-size: 12px;
  white-space: nowrap;
  color: var(--el-text-color-primary);
}

.endpoint-desc {
  font-size: 12.5px;
  line-height: 1.45;
}

.example-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.example-item {
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
  padding: 10px 12px;
}

.example-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 6px;
}

.example-label {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--el-text-color-regular);
}

.example-code {
  margin: 0;
  padding: 8px 10px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: 6px;
  background: var(--el-bg-color);
  font-family: var(--app-font-mono);
  font-size: 12px;
  line-height: 1.5;
  overflow-x: auto;
  white-space: pre;
  color: var(--el-text-color-primary);
}

@media (max-width: 640px) {
  .endpoint-row {
    grid-template-columns: 52px 1fr;
  }

  .endpoint-desc {
    grid-column: 1 / -1;
  }
}
</style>
