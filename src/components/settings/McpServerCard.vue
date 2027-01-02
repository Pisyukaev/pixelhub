<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage, ElMessageBox } from 'element-plus';
import { Connection, CopyDocument, Key, Link, Refresh, Setting } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import {
  getMcpServerStatus,
  regenerateMcpServerToken,
  updateMcpServerSettings,
} from '../../api/mcpServer';
import type { McpServerStatus } from '../../types/mcpServer';

const { t } = useI18n();

const status = ref<McpServerStatus | null>(null);
const loading = ref(false);
const saving = ref(false);
const portDraft = ref(47636);
const activeCollapse = ref<string[]>([]);

const statusTagType = computed<'info' | 'success' | 'danger'>(() => {
  if (!status.value || !status.value.enabled) return 'info';
  if (status.value.error || !status.value.running) return 'danger';
  return 'success';
});

const statusTagLabel = computed(() => {
  if (!status.value || !status.value.enabled) return t('appSettings.mcpServer.statusOff');
  if (status.value.error || !status.value.running) return t('appSettings.mcpServer.statusError');
  return t('appSettings.mcpServer.statusOn', { port: status.value.port });
});

const portChanged = computed(() => {
  return status.value !== null && portDraft.value !== status.value.port;
});

const endpointUrl = computed(() => {
  return status.value?.endpoint_url ?? `http://127.0.0.1:${portDraft.value}/mcp`;
});

const tokenForSnippet = computed(() => {
  return status.value?.token || '<TOKEN>';
});

const tools = computed(() => [
  { kind: 'read', name: 'list_devices', desc: t('appSettings.mcpServer.toolListDevices') },
  { kind: 'read', name: 'get_device_screens', desc: t('appSettings.mcpServer.toolGetScreens') },
  { kind: 'read', name: 'get_system_metrics', desc: t('appSettings.mcpServer.toolGetMetrics') },
  { kind: 'write', name: 'set_brightness', desc: t('appSettings.mcpServer.toolBrightness') },
  { kind: 'write', name: 'set_screen_power', desc: t('appSettings.mcpServer.toolPower') },
  { kind: 'write', name: 'set_ambient_light', desc: t('appSettings.mcpServer.toolAmbientLight') },
  { kind: 'write', name: 'send_screen_text', desc: t('appSettings.mcpServer.toolScreenText') },
  { kind: 'write', name: 'send_screen_image', desc: t('appSettings.mcpServer.toolScreenImage') },
  { kind: 'write', name: 'select_dial', desc: t('appSettings.mcpServer.toolSelectDial') },
  { kind: 'write', name: 'set_pc_monitor', desc: t('appSettings.mcpServer.toolPcMonitor') },
]);

const connectPrompt = computed(() =>
  t('appSettings.mcpServer.connectPromptText', {
    url: endpointUrl.value,
    token: tokenForSnippet.value,
  }),
);

function syncFromStatus(next: McpServerStatus) {
  status.value = next;
  portDraft.value = next.port;
}

async function loadStatus() {
  loading.value = true;
  try {
    syncFromStatus(await getMcpServerStatus());
  } catch (err) {
    ElMessage.error(t('appSettings.mcpServer.saveError', { error: String(err) }));
  } finally {
    loading.value = false;
  }
}

async function applySettings(patch: Partial<{
  enabled: boolean;
  port: number;
}>) {
  if (!status.value) return;
  saving.value = true;
  try {
    const next = await updateMcpServerSettings({
      enabled: patch.enabled ?? status.value.enabled,
      port: patch.port ?? status.value.port,
    });
    syncFromStatus(next);
  } catch (err) {
    ElMessage.error(t('appSettings.mcpServer.saveError', { error: String(err) }));
    portDraft.value = status.value.port;
  } finally {
    saving.value = false;
  }
}

function handleApplyPort() {
  const port = Math.round(Number(portDraft.value));
  if (!Number.isFinite(port) || port < 1024 || port > 65535) {
    ElMessage.error(t('appSettings.mcpServer.portInvalid'));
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
      t('appSettings.mcpServer.regenerateConfirm'),
      t('appSettings.mcpServer.regenerateTitle'),
      {
        type: 'warning',
        confirmButtonText: t('appSettings.mcpServer.regenerate'),
        cancelButtonText: t('common.cancel'),
      },
    );
  } catch {
    return;
  }

  saving.value = true;
  try {
    syncFromStatus(await regenerateMcpServerToken());
    ElMessage.success(t('appSettings.mcpServer.tokenRegenerated'));
  } catch (err) {
    ElMessage.error(t('appSettings.mcpServer.saveError', { error: String(err) }));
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
      <span class="app-card-title">{{ t('appSettings.mcpServer.title') }}</span>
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
        :title="t('appSettings.mcpServer.enable')"
        :description="t('appSettings.mcpServer.enableDesc')"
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
        class="mcp-alert"
      />

      <SettingRow
        :icon="Link"
        :title="t('appSettings.mcpServer.endpoint')"
        :description="t('appSettings.mcpServer.endpointDesc')"
        stacked
      >
        <div class="copy-row">
          <el-input :model-value="endpointUrl" readonly class="mono-input" />
          <el-button
            :icon="CopyDocument"
            @click="copyText(endpointUrl, 'appSettings.mcpServer.endpointCopied')"
          >
            {{ t('appSettings.mcpServer.copy') }}
          </el-button>
        </div>
      </SettingRow>

      <SettingRow
        :icon="Setting"
        :title="t('appSettings.mcpServer.port')"
        :description="t('appSettings.mcpServer.portDesc')"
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
            {{ t('appSettings.mcpServer.apply') }}
          </el-button>
        </div>
      </SettingRow>

      <SettingRow
        :icon="Key"
        :title="t('appSettings.mcpServer.token')"
        :description="t('appSettings.mcpServer.tokenDesc')"
        stacked
      >
        <div class="copy-row">
          <el-input
            :model-value="status?.token ?? ''"
            type="password"
            show-password
            readonly
            autocomplete="off"
            :placeholder="t('appSettings.mcpServer.tokenEmpty')"
            class="mono-input"
          />
          <el-button
            :icon="CopyDocument"
            :disabled="!status?.token"
            @click="status?.token && copyText(status.token, 'appSettings.mcpServer.tokenCopied')"
          >
            {{ t('appSettings.mcpServer.copy') }}
          </el-button>
          <el-button
            :icon="Refresh"
            :disabled="loading || saving"
            @click="handleRegenerateToken"
          >
            {{ t('appSettings.mcpServer.regenerate') }}
          </el-button>
        </div>
      </SettingRow>

      <el-collapse v-model="activeCollapse" class="mcp-docs-collapse">
        <el-collapse-item :title="t('appSettings.mcpServer.docsTitle')" name="docs">
          <div class="mcp-docs">
            <p class="mcp-docs-note">{{ t('appSettings.mcpServer.runningNote') }}</p>

            <div class="snippet-list">
              <div class="snippet-item">
                <div class="snippet-head">
                  <span class="snippet-label">{{ t('appSettings.mcpServer.connectPromptTitle') }}</span>
                  <el-button
                    text
                    size="small"
                    :icon="CopyDocument"
                    @click="copyText(connectPrompt, 'appSettings.mcpServer.promptCopied')"
                  >
                    {{ t('appSettings.mcpServer.copy') }}
                  </el-button>
                </div>
                <pre class="snippet-code prompt-code"><code>{{ connectPrompt }}</code></pre>
              </div>
            </div>

            <div class="tool-list">
              <div v-for="tool in tools" :key="tool.name" class="tool-row">
                <el-tag
                  size="small"
                  :type="tool.kind === 'read' ? 'success' : 'primary'"
                  effect="light"
                  class="kind-tag"
                >
                  {{ tool.kind === 'read' ? t('appSettings.mcpServer.kindRead') : t('appSettings.mcpServer.kindWrite') }}
                </el-tag>
                <code class="tool-name">{{ tool.name }}</code>
                <span class="app-muted tool-desc">{{ tool.desc }}</span>
              </div>
            </div>
          </div>
        </el-collapse-item>
      </el-collapse>
    </div>
  </section>
</template>

<style scoped>
.mcp-alert {
  margin: 4px 0 12px;
}

.mcp-alert + :deep(.setting-row) {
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

.copy-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.mono-input {
  flex: 1;
  min-width: 0;
}

.mono-input :deep(.el-input__inner) {
  font-family: var(--app-font-mono);
  font-size: 12.5px;
}

.mcp-docs-collapse {
  --el-collapse-header-bg-color: transparent;
  --el-collapse-content-bg-color: transparent;
  --el-collapse-border-color: var(--el-border-color-lighter);
  margin-top: 8px;
  border-top: 1px solid var(--el-border-color-lighter);
  border-bottom: none;
}

.mcp-docs-collapse :deep(.el-collapse-item__header) {
  font-size: 13.5px;
  font-weight: 500;
  color: var(--el-text-color-primary);
}

.mcp-docs-collapse :deep(.el-collapse-item__wrap) {
  border-bottom: none;
}

.mcp-docs-collapse :deep(.el-collapse-item__content) {
  padding-bottom: 4px;
}

.mcp-docs {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.mcp-docs-note {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--el-text-color-secondary);
}

.snippet-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.snippet-item {
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
  padding: 10px 12px;
}

.snippet-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 6px;
}

.snippet-label {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--el-text-color-regular);
}

.snippet-code {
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

.prompt-code {
  white-space: pre-wrap;
  word-break: break-word;
}

.tool-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.tool-row {
  display: grid;
  grid-template-columns: 58px 168px 1fr;
  align-items: baseline;
  gap: 10px;
  font-size: 12.5px;
  padding: 8px 10px;
  border-radius: var(--app-radius-sm);
  background: var(--el-fill-color-light);
}

.kind-tag {
  justify-self: start;
  font-family: var(--app-font-mono);
}

.tool-name {
  font-family: var(--app-font-mono);
  font-size: 12px;
  white-space: nowrap;
  color: var(--el-text-color-primary);
}

.tool-desc {
  font-size: 12.5px;
  line-height: 1.45;
}

@media (max-width: 640px) {
  .tool-row {
    grid-template-columns: 58px 1fr;
  }

  .tool-desc {
    grid-column: 1 / -1;
  }
}
</style>
