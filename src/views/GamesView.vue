<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { open } from '@tauri-apps/plugin-dialog';
import { Document, Grid, Monitor, RefreshLeft, VideoPlay } from '@element-plus/icons-vue';

import SettingRow from '../components/ui/SettingRow.vue';
import { getGameSetup, installGameGsiConfig } from '../api/games';
import {
  GAME_IDS,
  gameLayout,
  gamePreset,
  GAMES,
  loadGameSettings,
  restoreDeviceScreens,
  saveGameSettings,
  showGameScreens,
  useGames,
} from '../composables/useGames';
import type { GameId, GameSetup } from '../types/games';
import { sameLayout } from '../utils/gameScreenCanvas';
import { parseDeviceIp } from '../utils/device';
import { renderScreen, type RenderedScreen } from '../utils/screenRender';

const { t } = useI18n();
const route = useRoute();
const { status, showing } = useGames();

const deviceIp = computed(() => parseDeviceIp(route.params.id as string));

const selectedGame = ref<GameId>('dota2');
const gameDesc = computed(() => GAMES[selectedGame.value]);

const enabled = ref(false);
const preset = ref('default');
const layout = ref<(string | null)[]>([null, null, null, null, null]);
let hydrating = false;

function hydrateSettings() {
  hydrating = true;
  const settings = deviceIp.value ? loadGameSettings(deviceIp.value, selectedGame.value) : { enabled: false };
  enabled.value = settings.enabled;
  preset.value = gamePreset(selectedGame.value, settings);
  layout.value = [...gameLayout(selectedGame.value, settings)];
  hydrating = false;
}

hydrateSettings();

watch(selectedGame, () => {
  hydrateSettings();
  void loadSetup();
  void renderPreviews();
});

watch(deviceIp, () => {
  hydrateSettings();
});

watch(enabled, (value) => {
  if (hydrating || !deviceIp.value) return;
  saveGameSettings(deviceIp.value, selectedGame.value, { enabled: value });
});

const layoutModified = computed(
  () => !sameLayout(layout.value, gameDesc.value.presetLayout(preset.value)),
);

function saveLayout() {
  if (!deviceIp.value) return;
  saveGameSettings(deviceIp.value, selectedGame.value, {
    preset: preset.value,
    screens: layoutModified.value ? [...layout.value] : undefined,
  });
}

function choosePreset(value: string) {
  preset.value = value;
  layout.value = [...gameDesc.value.presetLayout(value)];
  saveLayout();
}

/** `'none'` in the picker stands for "keep the screen as it is" (null in the layout). */
function chooseWidget(screen: number, value: string) {
  const next = [...layout.value];
  next[screen] = value === 'none' ? null : value;
  layout.value = next;
  saveLayout();
}

function gameStatusMeta(gameId: GameId) {
  const desc = GAMES[gameId];
  const current = status.value;
  const name = desc.label;
  if (!current) return { type: 'info', label: t('games.statusWaiting', { game: name }) } as const;
  if (desc.error(current)) return { type: 'danger', label: t('games.statusServerError') } as const;
  if (desc.isPlaying(current)) return { type: 'success', label: t('games.statusInMatch') } as const;
  if (desc.isConnected(current)) return { type: 'primary', label: t('games.statusConnected', { game: name }) } as const;
  return { type: 'info', label: t('games.statusWaiting', { game: name }) } as const;
}

const currentStatus = computed(() => gameStatusMeta(selectedGame.value));
const currentError = computed(() => (status.value ? gameDesc.value.error(status.value) : null));
const inMatch = computed(() => (status.value ? gameDesc.value.isPlaying(status.value) : false));
const isShowingThis = computed(
  () => !!deviceIp.value && showing.value[deviceIp.value] === selectedGame.value,
);
const isShowingAny = computed(() => !!deviceIp.value && !!showing.value[deviceIp.value]);

const presetOptions = computed(() =>
  gameDesc.value.presetIds.map((id) => ({
    value: id,
    label: t(`games.${selectedGame.value}.preset.${id}`),
  })),
);

const widgetOptions = computed(() => [
  ...gameDesc.value.widgets.map((id) => ({
    value: id,
    label: t(`games.${selectedGame.value}.widget.${id}`),
  })),
  { value: 'none', label: t('games.widgetNone') },
]);

const setup = ref<GameSetup | null>(null);
const installing = ref(false);
const sending = ref(false);

async function loadSetup() {
  const game = selectedGame.value;
  try {
    const result = await getGameSetup(game);
    if (selectedGame.value === game) setup.value = result;
  } catch (e) {
    console.error(`[${GAMES[game].label}] setup check failed`, e);
  }
}

async function install(gamePath?: string) {
  const game = selectedGame.value;
  installing.value = true;
  try {
    const file = await installGameGsiConfig(game, gamePath);
    ElMessage.success(t('games.configInstalled', { file }));
    await loadSetup();
  } catch (e) {
    ElMessage.error(t('games.configError', { error: String(e) }));
  } finally {
    installing.value = false;
  }
}

async function chooseFolder() {
  const folder = await open({
    directory: true,
    title: t(`games.${selectedGame.value}.chooseFolderTitle`),
  });
  if (typeof folder === 'string') await install(folder);
}

async function toggleDeviceScreens() {
  if (!deviceIp.value) return;
  sending.value = true;
  try {
    if (isShowingThis.value) await restoreDeviceScreens(deviceIp.value);
    else await showGameScreens(deviceIp.value, selectedGame.value);
  } finally {
    sending.value = false;
  }
}

// Preview: the current match, or a sample one.
const previews = ref<(RenderedScreen | null)[]>([]);
let renderSeq = 0;

async function renderPreviews() {
  const seq = ++renderSeq;
  const game = selectedGame.value;
  const desc = GAMES[game];
  const current = status.value;
  const liveMatch = !!current && desc.isPlaying(current);
  const values = liveMatch && current
    ? (game === 'dota2' ? current.dota2.values : current.cs2.values)
    : undefined;
  const screens = liveMatch && current
    ? desc.buildLiveScreens(current, layout.value)
    : desc.buildSampleScreens(layout.value);

  const rendered = await Promise.all(
    [0, 1, 2, 3, 4].map(async (i) => {
      const screen = screens.find((s) => s.config.screenIndex === i);
      if (!screen) return null;
      if (!screen.animatedBackground) {
        return renderScreen(screen.config, { paint: screen.paint, values });
      }
      const gifPromise = screen.animatedBackground();
      const quick = await Promise.race([
        gifPromise,
        new Promise<undefined>((r) => window.setTimeout(() => r(undefined), 50)),
      ]);
      if (quick) {
        return renderScreen(screen.config, {
          paint: screen.paint,
          values,
          animatedBackground: () => Promise.resolve(quick),
        });
      }
      const still = await renderScreen(screen.config, { paint: screen.paint, values });
      void gifPromise.then(async (gif) => {
        if (!gif || seq !== renderSeq) return;
        const animated = await renderScreen(screen.config, {
          paint: screen.paint,
          values,
          animatedBackground: () => Promise.resolve(gif),
        });
        if (seq !== renderSeq) return;
        const next = [...previews.value];
        next[i] = animated;
        previews.value = next;
      });
      return still;
    }),
  );
  if (seq === renderSeq) previews.value = rendered;
}

watch(
  () => {
    const current = status.value;
    const game = selectedGame.value;
    if (!current) return [game, false, null, layout.value];
    return game === 'dota2'
      ? [game, current.dota2.connected && current.dota2.game.active, current.dota2.values, current.dota2.game, layout.value]
      : [game, current.cs2.connected && current.cs2.game.active, current.cs2.values, current.cs2.game, layout.value];
  },
  renderPreviews,
  { deep: true },
);

let setupTimer: number | undefined;
onMounted(() => {
  void loadSetup();
  void renderPreviews();
  setupTimer = window.setInterval(() => void loadSetup(), 15000);
});
onUnmounted(() => window.clearInterval(setupTimer));
</script>

<template>
  <div class="games">
    <div class="game-switcher" role="tablist" :aria-label="t('games.screens')">
      <button
        v-for="id in GAME_IDS"
        :key="id"
        type="button"
        role="tab"
        :aria-selected="selectedGame === id"
        :class="['game-tab', { active: selectedGame === id }]"
        @click="selectedGame = id"
      >
        <span :class="['game-mark', id]" aria-hidden="true">{{ GAMES[id].mark }}</span>
        <span class="game-tab-label">{{ GAMES[id].label }}</span>
        <span
          v-if="deviceIp && loadGameSettings(deviceIp, id).enabled"
          class="game-dot"
          :class="{ playing: status && GAMES[id].isPlaying(status) }"
        />
      </button>
    </div>

    <section class="app-card">
      <div class="app-card-header">
        <div class="title-row">
          <span :class="['game-mark', selectedGame]" aria-hidden="true">{{ gameDesc.mark }}</span>
          <span class="app-card-title">{{ gameDesc.label }}</span>
        </div>
        <el-tag :type="currentStatus.type" effect="light" round>{{ currentStatus.label }}</el-tag>
      </div>

      <div class="app-card-body">
        <el-alert v-if="currentError" type="error" :title="currentError" show-icon :closable="false" />

        <SettingRow :icon="Monitor" :title="t('games.autoSwitch')" :description="t('games.autoSwitchDesc')">
          <el-switch v-model="enabled" :disabled="!deviceIp" />
        </SettingRow>

        <SettingRow
          :icon="Document"
          :title="t('games.config')"
          :description="setup?.path
            ? t('games.configFound', { game: gameDesc.label, path: setup.path })
            : t(`games.${selectedGame}.configNotFound`)"
        >
          <el-tag v-if="setup?.config_installed" type="success" effect="light" round>
            {{ t('games.installed') }}
          </el-tag>
          <el-button
            v-if="setup?.path"
            :type="setup.config_installed ? 'default' : 'primary'"
            :plain="!setup.config_installed"
            :loading="installing"
            @click="install()"
          >
            {{ setup.config_installed ? t('games.reinstall') : t('games.install') }}
          </el-button>
          <el-button :loading="installing && !setup?.path" @click="chooseFolder">
            {{ t('games.chooseFolder') }}
          </el-button>
        </SettingRow>

        <p class="app-muted hint">{{ t('games.restartHint', { game: gameDesc.label }) }}</p>
      </div>
    </section>

    <section class="app-card">
      <div class="app-card-header">
        <span class="app-card-title">{{ t('games.screens') }}</span>
        <div class="header-actions">
          <el-button
            v-if="isShowingAny && !isShowingThis"
            :loading="sending"
            @click="deviceIp && restoreDeviceScreens(deviceIp)"
          >
            {{ t('games.restoreScreens') }}
          </el-button>
          <el-button
            :icon="VideoPlay"
            :type="isShowingThis ? 'default' : 'primary'"
            plain
            :loading="sending"
            :disabled="!deviceIp || (inMatch && enabled)"
            @click="toggleDeviceScreens"
          >
            {{ isShowingThis ? t('games.restoreScreens') : t('games.showOnDevice') }}
          </el-button>
        </div>
      </div>
      <div class="app-card-body">
        <SettingRow :icon="Grid" :title="t('games.layout')" :description="t('games.layoutDesc')">
          <el-tag v-if="layoutModified" type="warning" effect="light" round>{{ t('games.modified') }}</el-tag>
          <el-button v-if="layoutModified" :icon="RefreshLeft" :disabled="!deviceIp" @click="choosePreset(preset)">
            {{ t('games.resetToPreset') }}
          </el-button>
          <el-select
            :model-value="preset"
            class="preset-select"
            :disabled="!deviceIp"
            @update:model-value="choosePreset"
          >
            <el-option v-for="o in presetOptions" :key="o.value" :value="o.value" :label="o.label" />
          </el-select>
        </SettingRow>

        <p class="app-muted preview-note">
          {{ inMatch ? t('games.previewLive') : t('games.previewSample') }}
        </p>
        <div class="preview-strip">
          <figure v-for="i in 5" :key="i" class="preview">
            <div class="lcd">
              <template v-if="previews[i - 1]">
                <img
                  v-if="previews[i - 1]!.animatedGifUrl"
                  :src="previews[i - 1]!.animatedGifUrl!"
                  :alt="t('games.screenN', { n: i })"
                  class="lcd-layer"
                  draggable="false"
                />
                <img
                  v-if="previews[i - 1]!.dataUrl"
                  :src="previews[i - 1]!.dataUrl"
                  :alt="t('games.screenN', { n: i })"
                  class="lcd-layer"
                  draggable="false"
                />
              </template>
              <div v-else-if="previews.length && !layout[i - 1]" class="lcd-kept">
                {{ t('games.keptHint') }}
              </div>
            </div>
            <figcaption>
              <span class="screen-no">{{ i }}.</span>
              <el-select
                :model-value="layout[i - 1] ?? 'none'"
                size="small"
                :disabled="!deviceIp"
                :aria-label="t('games.screenN', { n: i })"
                @update:model-value="(v: string) => chooseWidget(i - 1, v)"
              >
                <el-option v-for="o in widgetOptions" :key="o.value" :value="o.value" :label="o.label" />
              </el-select>
            </figcaption>
          </figure>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.games {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.game-switcher {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.game-tab {
  display: inline-flex;
  align-items: center;
  gap: 9px;
  padding: 8px 14px;
  border-radius: 10px;
  border: 1px solid var(--el-border-color);
  background: var(--el-bg-color);
  color: var(--el-text-color-regular);
  font-size: 13.5px;
  font-weight: 500;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s, color 0.15s;
}

.game-tab:hover {
  border-color: var(--el-color-primary-light-5);
  color: var(--el-text-color-primary);
}

.game-tab.active {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
  color: var(--el-color-primary);
  font-weight: 600;
}

.game-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--el-color-info);
}

.game-dot.playing {
  background: var(--el-color-success);
}

.title-row,
.header-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}

.game-mark {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 28px;
  height: 28px;
  padding: 0 5px;
  border-radius: 7px;
  color: #fff;
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.02em;
}

.game-mark.dota2 {
  background: linear-gradient(135deg, #b8261b, #5c0d08);
}

.game-mark.cs2 {
  background: linear-gradient(135deg, #d97706, #1d4e89);
}

.hint {
  margin: 4px 0 0 48px;
  font-size: 12.5px;
}

.preview-note {
  margin: 0 0 14px;
  font-size: 12.5px;
}

.preview-strip {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 14px;
}

.preview {
  margin: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.lcd {
  position: relative;
  aspect-ratio: 1;
  border-radius: 10px;
  overflow: hidden;
  background: #000;
  box-shadow: 0 0 0 4px var(--app-screen-bezel), 0 8px 20px rgba(0, 0, 0, 0.2);
}

.lcd-layer {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  display: block;
  image-rendering: pixelated;
}

.lcd-kept {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 10px;
  text-align: center;
  font-size: 12px;
  line-height: 1.35;
  color: #8a93a6;
  background: repeating-linear-gradient(135deg, #0b0d12 0 8px, #11141b 8px 16px);
}

figcaption {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--el-text-color-secondary);
  min-width: 0;
}

figcaption .el-select {
  flex: 1;
  min-width: 0;
}

.preset-select {
  width: 180px;
}

@media (max-width: 760px) {
  .preview-strip {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
</style>
