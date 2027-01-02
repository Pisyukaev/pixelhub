<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessage } from 'element-plus';
import {
  Bell,
  Check,
  Clock,
  CopyDocument,
  Cpu,
  Delete,
  Link,
  MagicStick,
  Monitor,
  Picture,
  RefreshRight,
  Setting,
  Upload,
} from '@element-plus/icons-vue';

import AssistantMascotCanvas from '../components/times-gate/AssistantMascotCanvas.vue';
import SettingRow from '../components/ui/SettingRow.vue';
import {
  assistantsRevision,
  attachAssistantsView,
  bumpMascotsRevision,
  clearAllAssistantSessions,
  detachAssistantsView,
  installHooksForAgent,
  loadAssistantSettings,
  refreshAssistantIntegrations,
  saveAssistantSettings,
  simulateSessionEvent,
  uninstallHooksForAgent,
  useAssistants,
} from '../composables/useAssistants';
import { useDevices } from '../composables/useDevices';
import { loadPcMonitorSettings, pcMonitorRevision } from '../composables/usePcMonitorSend';
import {
  AGENT_LABELS,
  AGENT_STATES,
  BUILTIN_AGENTS,
  MASCOT_PACK_IDS,
  type AgentState,
  type AssistantLayoutMode,
  type AssistantMascotConfig,
  type AssistantSession,
  type MascotPackId,
} from '../types/assistant';
import {
  loadMascotConfig,
  MASCOT_FRAME_COUNT,
  MASCOT_FRAME_DELAY_MS,
  MASCOT_PALETTES,
  resolveCustomSprite,
  resolveMascotPack,
  saveMascotConfig,
  STATE_COLORS,
} from '../utils/assistantMascots';
import {
  getAssistantDeviceProfile,
  renderUniversalPreview,
  SAMPLE_ASSISTANT_SESSIONS,
} from '../utils/assistantScreens';
import { parseDeviceIp } from '../utils/device';
import { pruneStoredImages, storeLocalImage } from '../utils/screenImages';
import { loadScreenImageAsset } from '../utils/screenRender';

const { t } = useI18n();
const route = useRoute();
const { findByRouteId } = useDevices();
const { status, integrations, deviceAssignments } = useAssistants();

const routeId = computed(() => route.params.id as string);
const device = computed(() => findByRouteId(routeId.value));
const deviceIp = computed(() => parseDeviceIp(routeId.value) ?? '');
const profile = computed(() => getAssistantDeviceProfile(device.value?.device_type));
const isMultiScreen = computed(() => profile.value.family === 'times-gate');

const settings = computed(() => {
  void assistantsRevision.value;
  return deviceIp.value
    ? loadAssistantSettings(deviceIp.value)
    : {
        enabled: false,
        screens: [1, 2, 3, 4],
        layoutMode: 'multi' as AssistantLayoutMode,
        animated: false,
        showMetrics: true,
        showDetails: true,
        timeoutSeconds: 600,
        ambientAlert: false,
      };
});

/** Queue position (1-based) of a selected screen slot, or null if unselected. */
function slotOrder(slot: number): number | null {
  const idx = settings.value.screens.indexOf(slot);
  return idx >= 0 ? idx + 1 : null;
}

/** True if this slot currently shows a live assistant session on the device. */
function isSlotLive(slot: number): boolean {
  if (!deviceIp.value) return false;
  return Boolean(deviceAssignments.value[deviceIp.value]?.[slot]);
}

function slotCaption(slot: number): string {
  const order = slotOrder(slot);
  if (order === null) return t('assistants.slotKept');
  if (isSlotLive(slot)) return t('assistants.slotLive');
  if (status.value.sessions.length > 0) {
    return t('assistants.slotWaitingForSession', { n: order });
  }
  return t('assistants.slotOrder', { n: order });
}

const mascotConfig = ref<AssistantMascotConfig>(loadMascotConfig());

const pcMonitorSlot = computed(() => {
  void pcMonitorRevision.value;
  if (!deviceIp.value || !isMultiScreen.value) return null;
  const pm = loadPcMonitorSettings(deviceIp.value);
  return pm?.enabled ? pm.lcdIndex : null;
});

const pcMonitorConflictSlot = computed(() => {
  if (pcMonitorSlot.value === null) return null;
  return settings.value.screens.includes(pcMonitorSlot.value) ? pcMonitorSlot.value : null;
});

function updateSetting<K extends keyof ReturnType<typeof loadAssistantSettings>>(
  key: K,
  value: ReturnType<typeof loadAssistantSettings>[K],
) {
  if (!deviceIp.value) return;
  saveAssistantSettings(deviceIp.value, { [key]: value });
}

function toggleScreenSlot(slot: number) {
  if (!deviceIp.value || !isMultiScreen.value) return;
  const current = new Set(settings.value.screens);
  if (current.has(slot)) current.delete(slot);
  else current.add(slot);
  saveAssistantSettings(deviceIp.value, { screens: [...current].sort((a, b) => a - b) });
}

// ---------------------------------------------------------------------------
// Simulator state
// ---------------------------------------------------------------------------
const simAgent = ref<string>('antigravity');
const simState = ref<AgentState>('working');
const simRunning = ref(false);

async function triggerSimulate(agent = simAgent.value, state = simState.value, sessionId?: string) {
  simRunning.value = true;
  try {
    const id = sessionId ?? `sim-${agent}`;
    await simulateSessionEvent({
      session_id: id,
      agent,
      state,
      tool: state === 'working' ? 'Edit' : state === 'waiting' ? 'Question' : undefined,
      project: 'pixelhub',
      model:
        agent === 'claude'
          ? 'Opus'
          : agent === 'antigravity'
            ? 'Gemini'
            : agent === 'codex'
              ? 'o3'
              : 'Flash',
      context_pct: agent === 'claude' ? 42 : agent === 'antigravity' ? 31 : 28,
      cost_usd: agent === 'claude' ? 0.45 : undefined,
      limit_pct: agent === 'claude' ? 18 : undefined,
    });
  } finally {
    simRunning.value = false;
  }
}

async function spawnSecondSession() {
  await triggerSimulate('codex', 'waiting', 'sim-codex-2');
}

async function clearSessions() {
  await clearAllAssistantSessions();
}

// ---------------------------------------------------------------------------
// Hooks / integrations
// ---------------------------------------------------------------------------
const claudeStatusline = ref(true);
const busyAgent = ref<string | null>(null);
const webhookExpanded = ref(false);

const webhookUrl = computed(() => `http://127.0.0.1:${status.value.port}/agent/event`);
const webhookSnippet = computed(
  () =>
    `curl -s -X POST ${webhookUrl.value} \\\n  -H "Content-Type: application/json" \\\n  -d '{"session_id":"my-1","agent":"custom","state":"working","tool":"Edit","project":"app","context_pct":35}'`,
);

async function copyWebhookSnippet() {
  try {
    await navigator.clipboard.writeText(webhookSnippet.value);
    ElMessage.success(t('assistants.webhookCopied'));
  } catch {
    ElMessage.warning(webhookUrl.value);
  }
}

async function handleInstallHooks(agent: string) {
  busyAgent.value = agent;
  try {
    const info = await installHooksForAgent(agent, agent === 'claude' && claudeStatusline.value);
    if (info.note) {
      ElMessage.warning(info.note);
    } else {
      ElMessage.success(t('assistants.hooksInstalled', { agent: AGENT_LABELS[agent] ?? agent }));
    }
  } catch (err) {
    ElMessage.error(t('assistants.hooksError', { error: String(err) }));
  } finally {
    busyAgent.value = null;
  }
}

async function handleUninstallHooks(agent: string) {
  busyAgent.value = agent;
  try {
    await uninstallHooksForAgent(agent);
    ElMessage.success(t('assistants.hooksRemoved', { agent: AGENT_LABELS[agent] ?? agent }));
  } catch (err) {
    ElMessage.error(t('assistants.hooksError', { error: String(err) }));
  } finally {
    busyAgent.value = null;
  }
}

// ---------------------------------------------------------------------------
// Mascot packs & custom sprite uploads
// ---------------------------------------------------------------------------
const spriteTarget = ref<string>('global');
const customThumbUrls = ref<Record<string, string>>({});
const animFrame = ref(0);
let animTimer: number | undefined;

function packFor(agent: string): MascotPackId {
  void assistantsRevision.value;
  return resolveMascotPack(agent, mascotConfig.value);
}

function setAgentPack(agent: string, pack: MascotPackId) {
  const next: AssistantMascotConfig = {
    ...mascotConfig.value,
    packs: { ...mascotConfig.value.packs, [agent]: pack },
  };
  mascotConfig.value = next;
  saveMascotConfig(next);
  bumpMascotsRevision();
}

function currentSpriteName(state: AgentState): string | null {
  if (spriteTarget.value === 'global') {
    return mascotConfig.value.globalSprites[state] ?? null;
  }
  return mascotConfig.value.agentSprites[spriteTarget.value]?.[state] ?? null;
}

async function loadCustomThumbs() {
  const names = new Set<string>();
  for (const v of Object.values(mascotConfig.value.globalSprites)) {
    if (v) names.add(v);
  }
  for (const map of Object.values(mascotConfig.value.agentSprites)) {
    for (const v of Object.values(map ?? {})) {
      if (v) names.add(v);
    }
  }
  for (const name of names) {
    if (customThumbUrls.value[name]) continue;
    try {
      const asset = await loadScreenImageAsset({ type: 'stored', source: name });
      customThumbUrls.value = { ...customThumbUrls.value, [name]: asset.dataUrl };
    } catch {
      // Ignore missing stored file; preview falls back to built-in sprite.
    }
  }
}

async function uploadSprite(state: AgentState) {
  try {
    const selected = await open({
      multiple: false,
      filters: [{ name: t('assistants.spriteFilter'), extensions: ['png', 'gif', 'jpg', 'jpeg', 'webp'] }],
    });
    if (!selected || Array.isArray(selected)) return;
    const stored = await storeLocalImage(selected);
    const next: AssistantMascotConfig = {
      packs: { ...mascotConfig.value.packs },
      globalSprites: { ...mascotConfig.value.globalSprites },
      agentSprites: { ...mascotConfig.value.agentSprites },
    };
    if (spriteTarget.value === 'global') {
      next.globalSprites[state] = stored.source;
    } else {
      next.agentSprites[spriteTarget.value] = {
        ...(next.agentSprites[spriteTarget.value] ?? {}),
        [state]: stored.source,
      };
    }
    mascotConfig.value = next;
    saveMascotConfig(next);
    bumpMascotsRevision();
    await loadCustomThumbs();
    ElMessage.success(t('assistants.spriteSaved'));
  } catch (err) {
    ElMessage.error(String(err));
  }
}

async function resetSprite(state: AgentState) {
  const next: AssistantMascotConfig = {
    packs: { ...mascotConfig.value.packs },
    globalSprites: { ...mascotConfig.value.globalSprites },
    agentSprites: { ...mascotConfig.value.agentSprites },
  };
  if (spriteTarget.value === 'global') {
    delete next.globalSprites[state];
  } else if (next.agentSprites[spriteTarget.value]) {
    const copy = { ...next.agentSprites[spriteTarget.value] };
    delete copy[state];
    if (Object.keys(copy).length === 0) delete next.agentSprites[spriteTarget.value];
    else next.agentSprites[spriteTarget.value] = copy;
  }
  mascotConfig.value = next;
  saveMascotConfig(next);
  bumpMascotsRevision();
  await pruneStoredImages();
}

const previewTargetPack = computed<MascotPackId>(() =>
  spriteTarget.value === 'global'
    ? packFor('claude')
    : packFor(spriteTarget.value),
);

// ---------------------------------------------------------------------------
// Universal preview renderer (interactive picker on Times Gate, single preview on AstroToo/Pixoo)
// ---------------------------------------------------------------------------
const slotPreviews = ref<Record<number, string>>({});
let previewSeq = 0;

function previewSessionForSlot(slot: number): AssistantSession {
  const assignedId = deviceIp.value ? deviceAssignments.value[deviceIp.value]?.[slot] : undefined;
  if (assignedId) {
    const found = status.value.sessions.find((s) => s.session_id === assignedId);
    if (found) return found;
  }
  if (status.value.sessions[0] && !isMultiScreen.value) {
    return status.value.sessions[0];
  }
  return SAMPLE_ASSISTANT_SESSIONS[slot % SAMPLE_ASSISTANT_SESSIONS.length];
}

async function renderPreviews() {
  const seq = ++previewSeq;
  const currentProfile = profile.value;
  const count = isMultiScreen.value ? 5 : 1;
  const next: Record<number, string> = {};

  for (let slot = 0; slot < count; slot++) {
    const session = previewSessionForSlot(slot);
    const badge =
      !isMultiScreen.value && status.value.sessions.length > 1
        ? `1/${status.value.sessions.length}`
        : null;
    next[slot] = await renderUniversalPreview(currentProfile, slot, session, settings.value, badge);
  }
  if (seq === previewSeq) slotPreviews.value = next;
}

watch(
  () => [
    profile.value.family,
    profile.value.canvasSize,
    status.value.sessions,
    deviceAssignments.value,
    settings.value.screens,
    settings.value.showMetrics,
    settings.value.showDetails,
    settings.value.animated,
    assistantsRevision.value,
  ],
  () => void renderPreviews(),
  { deep: true },
);

function stateTagType(state: AgentState): 'info' | 'primary' | 'success' | 'warning' | 'danger' {
  switch (state) {
    case 'waiting':
      return 'warning';
    case 'error':
      return 'danger';
    case 'working':
    case 'done':
      return 'success';
    case 'thinking':
      return 'primary';
    default:
      return 'info';
  }
}

function assignedSlotLabel(sessionId: string): string | null {
  const map = deviceIp.value ? deviceAssignments.value[deviceIp.value] : undefined;
  if (!map) return null;
  const entry = Object.entries(map).find(([, id]) => id === sessionId);
  if (!entry) return null;
  return isMultiScreen.value
    ? t('assistants.screenN', { n: Number(entry[0]) + 1 })
    : t('assistants.onDevice');
}

const integrationList = computed(() =>
  integrations.value.length > 0
    ? integrations.value
    : BUILTIN_AGENTS.map((agent) => ({
        agent,
        detected: false,
        installed: false,
        statusline_installed: false,
        config_path: '',
        note: null,
      })),
);

function hasCustomOverride(agent: string, state: AgentState): boolean {
  return Boolean(resolveCustomSprite(agent === 'global' ? 'claude' : agent, state, mascotConfig.value));
}

onMounted(() => {
  attachAssistantsView();
  void loadCustomThumbs();
  void renderPreviews();
  animTimer = window.setInterval(() => {
    animFrame.value = (animFrame.value + 1) % MASCOT_FRAME_COUNT;
  }, MASCOT_FRAME_DELAY_MS);
});

onUnmounted(() => {
  detachAssistantsView();
  if (animTimer !== undefined) {
    window.clearInterval(animTimer);
    animTimer = undefined;
  }
});
</script>

<template>
  <div class="assistants-page">
    <!-- 1. Listener status, active sessions & interactive simulator -->
    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <el-icon class="head-icon"><Cpu /></el-icon>
          <span class="app-card-title">{{ t('assistants.title') }}</span>
        </div>
        <div class="header-badges">
          <el-tag
            :type="status.listening ? 'success' : 'danger'"
            effect="light"
            round
          >
            {{
              status.listening
                ? t('assistants.listening', { port: status.port })
                : t('assistants.notListening')
            }}
          </el-tag>
          <el-button size="small" :icon="RefreshRight" @click="refreshAssistantIntegrations" />
        </div>
      </div>

      <div class="app-card-body">
        <el-alert
          v-if="status.error"
          type="error"
          :title="status.error"
          show-icon
          :closable="false"
          class="mb-12"
        />

        <SettingRow
          :icon="MagicStick"
          :title="t('assistants.enable')"
          :description="t('assistants.enableDesc')"
        >
          <el-switch
            :model-value="settings.enabled"
            :disabled="!deviceIp"
            @change="(v) => updateSetting('enabled', Boolean(v))"
          />
        </SettingRow>

        <div class="sessions-block">
          <div class="section-label">{{ t('assistants.activeSessions') }} ({{ status.sessions.length }})</div>
          <div v-if="status.sessions.length === 0" class="empty-hint">
            {{ t('assistants.noSessions') }}
          </div>
          <div v-else class="session-list">
            <div v-for="s in status.sessions" :key="s.session_id" class="session-row">
              <AssistantMascotCanvas
                :pack-id="packFor(s.agent)"
                :state="s.state"
                :size="36"
                :animated="settings.animated"
                :draw-border="false"
              />
              <div class="session-meta">
                <div class="session-top">
                  <strong>{{ AGENT_LABELS[s.agent] ?? s.agent }}</strong>
                  <el-tag size="small" :type="stateTagType(s.state)" effect="light">
                    {{ t(`assistants.states.${s.state}`) }}
                  </el-tag>
                  <el-tag v-if="assignedSlotLabel(s.session_id)" size="small" effect="plain">
                    {{ assignedSlotLabel(s.session_id) }}
                  </el-tag>
                </div>
                <div class="session-sub">
                  <span v-if="s.project">{{ s.project }}</span>
                  <span v-if="s.tool">· {{ s.tool }}</span>
                  <span v-if="s.model">· {{ s.model }}</span>
                  <span v-if="s.context_pct != null">· {{ Math.round(s.context_pct) }}% ctx</span>
                  <span v-if="s.cost_usd != null">· ${{ s.cost_usd.toFixed(2) }}</span>
                  <span v-if="s.limit_pct != null">· L{{ Math.round(s.limit_pct) }}%</span>
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="simulator-bar">
          <span class="section-label">{{ t('assistants.simulator') }}</span>
          <div class="sim-controls">
            <el-select v-model="simAgent" size="small" style="width: 140px">
              <el-option
                v-for="ag in BUILTIN_AGENTS"
                :key="ag"
                :label="AGENT_LABELS[ag]"
                :value="ag"
              />
            </el-select>
            <el-select v-model="simState" size="small" style="width: 132px">
              <el-option
                v-for="st in AGENT_STATES"
                :key="st"
                :label="t(`assistants.states.${st}`)"
                :value="st"
              />
            </el-select>
            <el-button size="small" type="primary" :loading="simRunning" @click="triggerSimulate()">
              {{ t('assistants.simSend') }}
            </el-button>
            <el-button size="small" @click="spawnSecondSession">
              {{ t('assistants.simSecond') }}
            </el-button>
            <el-button size="small" :icon="Delete" @click="clearSessions">
              {{ t('assistants.simClear') }}
            </el-button>
          </div>
        </div>
      </div>
    </section>

    <!-- 2. Connected agents & hook installer -->
    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <el-icon class="head-icon"><Link /></el-icon>
          <span class="app-card-title">{{ t('assistants.integrationsTitle') }}</span>
        </div>
        <span class="muted-note">{{ t('assistants.privacyNote') }}</span>
      </div>

      <div class="app-card-body">
        <div class="integration-list">
          <div v-for="info in integrationList" :key="info.agent" class="integration-row">
            <div class="integration-left">
              <AssistantMascotCanvas
                :pack-id="packFor(info.agent)"
                :state="info.installed ? 'done' : 'idle'"
                :size="32"
                :animated="false"
                :draw-border="false"
              />
              <div class="integration-info">
                <div class="integration-title-line">
                  <strong>{{ AGENT_LABELS[info.agent] ?? info.agent }}</strong>
                  <el-tag v-if="info.installed" size="small" type="success" effect="light">
                    {{ t('assistants.installed') }}
                  </el-tag>
                  <el-tag v-else-if="info.detected" size="small" type="info" effect="plain">
                    {{ t('assistants.detected') }}
                  </el-tag>
                </div>
                <div class="integration-path">{{ info.config_path }}</div>
                <div v-if="info.note" class="integration-note">{{ info.note }}</div>
              </div>
            </div>

            <div class="integration-actions">
              <el-checkbox
                v-if="info.agent === 'claude' && !info.installed"
                v-model="claudeStatusline"
                size="small"
              >
                statusLine
              </el-checkbox>
              <el-button
                v-if="!info.installed"
                size="small"
                type="primary"
                :loading="busyAgent === info.agent"
                @click="handleInstallHooks(info.agent)"
              >
                {{ t('assistants.installHooks') }}
              </el-button>
              <el-button
                v-else
                size="small"
                plain
                type="danger"
                :loading="busyAgent === info.agent"
                @click="handleUninstallHooks(info.agent)"
              >
                {{ t('assistants.removeHooks') }}
              </el-button>
            </div>
          </div>
        </div>

        <div class="webhook-block">
          <button type="button" class="webhook-toggle" @click="webhookExpanded = !webhookExpanded">
            <span>{{ t('assistants.webhookTitle') }}</span>
            <span class="webhook-url">{{ webhookUrl }}</span>
          </button>
          <div v-if="webhookExpanded" class="webhook-body">
            <p class="muted-note">{{ t('assistants.webhookDesc') }}</p>
            <div class="code-box">
              <pre>{{ webhookSnippet }}</pre>
              <el-button size="small" :icon="CopyDocument" @click="copyWebhookSnippet">
                {{ t('assistants.copy') }}
              </el-button>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- 3. Device display & interactive screen picker -->
    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <el-icon class="head-icon"><Monitor /></el-icon>
          <span class="app-card-title">{{ t('assistants.displayTitle') }}</span>
        </div>
        <el-tag size="small" effect="plain" round>
          {{ device?.device_type ?? 'Times Gate' }} · {{ profile.canvasSize }}×{{ profile.canvasSize }}
        </el-tag>
      </div>

      <div class="app-card-body">
        <!-- Times Gate: interactive visual preview picker -->
        <template v-if="isMultiScreen">
          <div class="picker-header">
            <div>
              <div class="picker-title">{{ t('assistants.slots') }}</div>
              <p class="muted-note">{{ t('assistants.slotsHint') }}</p>
              <p class="muted-note picker-rule">{{ t('assistants.slotsRule') }}</p>
            </div>
            <el-tag size="small" type="primary" effect="light" round>
              {{ t('assistants.selectedCount', { n: settings.screens.length }) }}
            </el-tag>
          </div>

          <div class="preview-picker-grid">
            <button
              v-for="slot in [0, 1, 2, 3, 4]"
              :key="slot"
              type="button"
              role="checkbox"
              :aria-checked="settings.screens.includes(slot)"
              class="picker-card"
              :class="{
                selected: settings.screens.includes(slot),
                live: isSlotLive(slot),
                standby: settings.screens.includes(slot) && status.sessions.length > 0 && !isSlotLive(slot),
              }"
              @click="toggleScreenSlot(slot)"
            >
              <div class="picker-frame">
                <img
                  v-if="slotPreviews[slot]"
                  :src="slotPreviews[slot]"
                  :alt="`Screen ${slot + 1}`"
                  class="preview-img"
                />
                <span v-if="slotOrder(slot) !== null" class="order-badge">
                  #{{ slotOrder(slot) }}
                </span>
                <span class="picker-check" :class="{ checked: settings.screens.includes(slot) }">
                  <el-icon v-if="settings.screens.includes(slot)"><Check /></el-icon>
                </span>
                <span v-if="pcMonitorSlot === slot" class="pc-badge">PC</span>
              </div>
              <div class="picker-caption">
                <span class="picker-name">{{ t('assistants.screenN', { n: slot + 1 }) }}</span>
                <span class="picker-state">{{ slotCaption(slot) }}</span>
              </div>
            </button>
          </div>

          <el-alert
            v-if="pcMonitorConflictSlot !== null"
            type="warning"
            :title="t('assistants.pcMonitorConflict', { n: pcMonitorConflictSlot + 1 })"
            show-icon
            :closable="false"
            class="mb-12"
          />

          <SettingRow
            :icon="Setting"
            :title="t('assistants.layoutMode')"
            :description="t('assistants.layoutModeDesc')"
          >
            <el-segmented
              :model-value="settings.layoutMode"
              :options="[
                { label: t('assistants.layoutMulti'), value: 'multi' },
                { label: t('assistants.layoutSingle'), value: 'single' },
              ]"
              @change="(v) => updateSetting('layoutMode', v as AssistantLayoutMode)"
            />
          </SettingRow>
        </template>

        <!-- Single-screen devices (AstroToo / Pixoo / Ditoo) -->
        <template v-else>
          <div class="single-preview-row">
            <div class="single-preview-frame" :class="profile.family">
              <img
                v-if="slotPreviews[0]"
                :src="slotPreviews[0]"
                :alt="device?.device_type ?? 'Device preview'"
                class="preview-img"
              />
            </div>
            <div class="single-preview-info">
              <div class="picker-title">{{ t('assistants.singlePreviewTitle') }}</div>
              <p class="muted-note">
                {{
                  t('assistants.singleDeviceDesc', {
                    model: device?.device_type ?? 'Divoom',
                    size: profile.canvasSize,
                  })
                }}
              </p>
            </div>
          </div>
        </template>

        <SettingRow
          :icon="MagicStick"
          :title="t('assistants.animated')"
          :description="t('assistants.animatedDesc')"
        >
          <el-switch
            :model-value="settings.animated"
            @change="(v) => updateSetting('animated', Boolean(v))"
          />
        </SettingRow>

        <SettingRow
          :icon="Monitor"
          :title="t('assistants.showMetrics')"
          :description="t('assistants.showMetricsDesc')"
        >
          <el-switch
            :model-value="settings.showMetrics"
            @change="(v) => updateSetting('showMetrics', Boolean(v))"
          />
        </SettingRow>

        <SettingRow
          v-if="profile.supportsAmbientLight"
          :icon="Bell"
          :title="t('assistants.ambientAlert')"
          :description="t('assistants.ambientAlertDesc')"
        >
          <el-switch
            :model-value="settings.ambientAlert"
            @change="(v) => updateSetting('ambientAlert', Boolean(v))"
          />
        </SettingRow>

        <SettingRow
          :icon="Clock"
          :title="t('assistants.timeout')"
          :description="t('assistants.timeoutDesc')"
        >
          <el-select
            :model-value="settings.timeoutSeconds"
            size="small"
            style="width: 140px"
            @change="(v) => updateSetting('timeoutSeconds', Number(v))"
          >
            <el-option :value="180" :label="t('assistants.timeoutMin', { n: 3 })" />
            <el-option :value="600" :label="t('assistants.timeoutMin', { n: 10 })" />
            <el-option :value="1800" :label="t('assistants.timeoutMin', { n: 30 })" />
            <el-option :value="3600" :label="t('assistants.timeoutMin', { n: 60 })" />
          </el-select>
        </SettingRow>
      </div>
    </section>

    <!-- 4. Mascot packs & custom sprites -->
    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <el-icon class="head-icon"><Picture /></el-icon>
          <span class="app-card-title">{{ t('assistants.mascotsTitle') }}</span>
        </div>
      </div>

      <div class="app-card-body">
        <p class="muted-note mb-12">{{ t('assistants.mascotsDesc') }}</p>

        <div class="pack-assignments">
          <div v-for="agent in BUILTIN_AGENTS" :key="agent" class="pack-row">
            <span class="pack-agent-name">{{ AGENT_LABELS[agent] }}</span>
            <div class="pack-choices">
              <button
                v-for="pack in MASCOT_PACK_IDS"
                :key="pack"
                type="button"
                class="pack-chip"
                :class="{ active: packFor(agent) === pack }"
                :title="MASCOT_PALETTES[pack].name"
                @click="setAgentPack(agent, pack)"
              >
                <AssistantMascotCanvas
                  :pack-id="pack"
                  state="idle"
                  :size="28"
                  :animated="false"
                  :draw-border="false"
                />
                <span>{{ MASCOT_PALETTES[pack].name }}</span>
              </button>
            </div>
          </div>
        </div>

        <div class="sprite-override-header">
          <span class="section-label">{{ t('assistants.customSprites') }}</span>
          <el-select v-model="spriteTarget" size="small" style="width: 170px">
            <el-option value="global" :label="t('assistants.targetGlobal')" />
            <el-option
              v-for="agent in BUILTIN_AGENTS"
              :key="agent"
              :value="agent"
              :label="AGENT_LABELS[agent]"
            />
          </el-select>
        </div>

        <div class="state-grid">
          <div v-for="st in AGENT_STATES" :key="st" class="state-card">
            <div class="state-preview">
              <img
                v-if="currentSpriteName(st) && customThumbUrls[currentSpriteName(st)!]"
                :src="customThumbUrls[currentSpriteName(st)!]"
                :alt="st"
                class="custom-thumb"
              />
              <AssistantMascotCanvas
                v-else
                :pack-id="previewTargetPack"
                :state="st"
                :size="64"
                :animated="settings.animated"
              />
            </div>
            <div class="state-name" :style="{ color: STATE_COLORS[st] }">
              {{ t(`assistants.states.${st}`) }}
            </div>
            <div class="state-actions">
              <el-button size="small" :icon="Upload" @click="uploadSprite(st)">
                {{ t('assistants.upload') }}
              </el-button>
              <el-button
                v-if="currentSpriteName(st)"
                size="small"
                text
                :title="t('assistants.reset')"
                @click="resetSprite(st)"
              >
                {{ t('assistants.reset') }}
              </el-button>
            </div>
            <span v-if="!currentSpriteName(st) && spriteTarget !== 'global' && hasCustomOverride(spriteTarget, st)" class="inherit-hint">
              {{ t('assistants.usingGlobal') }}
            </span>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.assistants-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.title-row,
.header-badges {
  display: flex;
  align-items: center;
  gap: 8px;
}

.head-icon {
  color: var(--el-color-primary);
}

.muted-note {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin: 0;
}

.mb-12 {
  margin-bottom: 12px;
}

.section-label {
  font-size: 12px;
  font-weight: 600;
  color: var(--el-text-color-secondary);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.sessions-block {
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px solid var(--el-border-color-lighter);
}

.empty-hint {
  margin-top: 8px;
  font-size: 13px;
  color: var(--el-text-color-secondary);
}

.session-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 8px;
}

.session-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--el-fill-color-lighter);
}

.session-meta {
  min-width: 0;
  flex: 1;
}

.session-top {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.session-sub {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
  margin-top: 2px;
}

.simulator-bar {
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px solid var(--el-border-color-lighter);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.sim-controls {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.integration-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.integration-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--el-fill-color-lighter);
  flex-wrap: wrap;
}

.integration-left {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  flex: 1;
}

.integration-info {
  min-width: 0;
}

.integration-title-line {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.integration-path {
  font-size: 11px;
  color: var(--el-text-color-secondary);
  font-family: Consolas, monospace;
  word-break: break-all;
}

.integration-note {
  font-size: 12px;
  color: var(--el-color-warning);
  margin-top: 2px;
}

.integration-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}

.webhook-block {
  margin-top: 12px;
  border-top: 1px solid var(--el-border-color-lighter);
  padding-top: 10px;
}

.webhook-toggle {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  background: transparent;
  border: 0;
  padding: 4px 0;
  cursor: pointer;
  color: var(--el-text-color-primary);
  font-size: 13px;
  font-weight: 500;
}

.webhook-url {
  font-size: 12px;
  font-family: Consolas, monospace;
  color: var(--el-color-primary);
}

.webhook-body {
  margin-top: 8px;
}

.code-box {
  margin-top: 6px;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--el-fill-color-dark);
}

.code-box pre {
  margin: 0;
  font-size: 11px;
  line-height: 1.45;
  overflow-x: auto;
  font-family: Consolas, monospace;
}

/* Interactive visual screen preview picker (Times Gate) */
.picker-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 12px;
}

.picker-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--el-text-color-primary);
  margin-bottom: 2px;
}

.preview-picker-grid {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 10px;
  margin-bottom: 14px;
}

.picker-card {
  appearance: none;
  padding: 8px;
  border-radius: 12px;
  border: 2px solid var(--el-border-color-lighter);
  background: var(--el-fill-color-lighter);
  cursor: pointer;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  transition: border-color 0.16s ease, transform 0.16s ease, opacity 0.16s ease, box-shadow 0.16s ease;
}

.picker-card:hover {
  border-color: var(--el-color-primary-light-5);
  transform: translateY(-1px);
}

.picker-card.selected {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
  box-shadow: 0 0 0 1px var(--el-color-primary-light-5);
}

.picker-frame {
  position: relative;
  width: 100%;
  aspect-ratio: 1 / 1;
  max-width: 128px;
  border-radius: 8px;
  overflow: hidden;
  background: #0b0e14;
}

.picker-card:not(.selected) .preview-img {
  opacity: 0.38;
  filter: grayscale(0.45);
}

.picker-card:hover:not(.selected) .preview-img {
  opacity: 0.68;
  filter: grayscale(0.1);
}

.picker-card.standby .preview-img {
  opacity: 0.58;
  filter: grayscale(0.25);
}

.picker-card.live {
  border-color: var(--el-color-success);
  box-shadow: 0 0 0 1px var(--el-color-success-light-5);
}

.picker-rule {
  margin-top: 3px;
}

.order-badge {
  position: absolute;
  top: 5px;
  left: 5px;
  padding: 1px 5px;
  border-radius: 5px;
  background: rgba(10, 14, 22, 0.78);
  border: 1px solid rgba(255, 255, 255, 0.25);
  color: #f8fafc;
  font-size: 10px;
  font-weight: 700;
}

.picker-check {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 20px;
  height: 20px;
  border-radius: 999px;
  border: 1.5px solid rgba(255, 255, 255, 0.55);
  background: rgba(10, 14, 22, 0.62);
  color: #ffffff;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
}

.picker-check.checked {
  background: var(--el-color-primary);
  border-color: #ffffff;
}

.pc-badge {
  position: absolute;
  bottom: 5px;
  left: 5px;
  padding: 1px 5px;
  border-radius: 4px;
  background: rgba(15, 23, 42, 0.85);
  border: 1px solid rgba(56, 189, 248, 0.5);
  color: #7dd3fc;
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.04em;
}

.picker-caption {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
}

.picker-name {
  font-size: 12px;
  font-weight: 600;
  color: var(--el-text-color-primary);
}

.picker-state {
  font-size: 10px;
  color: var(--el-text-color-secondary);
}

.picker-card.selected .picker-state {
  color: var(--el-color-primary);
  font-weight: 600;
}

/* Single-screen device preview (AstroToo / Pixoo / Ditoo) */
.single-preview-row {
  display: flex;
  align-items: center;
  gap: 16px;
  margin-bottom: 14px;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--el-border-color-lighter);
}

.single-preview-frame {
  width: 148px;
  height: 148px;
  border-radius: 12px;
  overflow: hidden;
  border: 2px solid var(--el-color-primary-light-5);
  background: #0b0e14;
  flex-shrink: 0;
}

.single-preview-frame.astrotoo {
  border-radius: 16px;
}

.single-preview-info {
  min-width: 0;
}

.preview-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  image-rendering: pixelated;
  display: block;
  transition: opacity 0.16s ease, filter 0.16s ease;
}

.pack-assignments {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.pack-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.pack-agent-name {
  font-size: 13px;
  font-weight: 600;
  min-width: 108px;
}

.pack-choices {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pack-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 8px;
  border-radius: 8px;
  border: 1px solid var(--el-border-color);
  background: var(--el-fill-color-blank);
  color: var(--el-text-color-primary);
  font-size: 12px;
  cursor: pointer;
}

.pack-chip.active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.sprite-override-header {
  margin-top: 16px;
  padding-top: 14px;
  border-top: 1px solid var(--el-border-color-lighter);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.state-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(128px, 1fr));
  gap: 10px;
  margin-top: 12px;
}

.state-card {
  padding: 10px;
  border-radius: 10px;
  background: var(--el-fill-color-lighter);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
}

.state-preview {
  width: 64px;
  height: 64px;
  border-radius: 8px;
  overflow: hidden;
  background: #0b0e14;
}

.custom-thumb {
  width: 64px;
  height: 64px;
  object-fit: cover;
  image-rendering: pixelated;
}

.state-name {
  font-size: 12px;
  font-weight: 700;
}

.state-actions {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
  justify-content: center;
}

.inherit-hint {
  font-size: 10px;
  color: var(--el-text-color-secondary);
}

@media (max-width: 720px) {
  .preview-picker-grid {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .single-preview-row {
    flex-direction: column;
    align-items: flex-start;
  }
}
</style>
