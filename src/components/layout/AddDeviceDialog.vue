<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Refresh } from '@element-plus/icons-vue';

import { btIsSupported, btListPairedDevices } from '../../api/bluetooth';
import { BT_DEVICE_MODELS, DEVICE_MODELS } from '../../constants';
import { getDeviceRouteId, useDevices } from '../../composables/useDevices';
import type { BtPairedDevice } from '../../types/device';
import { btMatrixSizeForModel } from '../../utils/device';

const { t } = useI18n();
const router = useRouter();
const { addDialogVisible, addDeviceByIp, addBluetoothDevice } = useDevices();

const mode = ref<'wifi' | 'bluetooth'>('wifi');

// Wi-Fi form
const ip = ref('');
const model = ref<string>(DEVICE_MODELS[0]);
const name = ref('');
const isAdding = ref(false);
const error = ref('');

const IPV4 = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;
const trimmedIp = computed(() => ip.value.trim());
const ipValid = computed(() => IPV4.test(trimmedIp.value));

// Bluetooth form
const btSupported = ref(true);
const btLoading = ref(false);
const btError = ref('');
const pairedDevices = ref<BtPairedDevice[]>([]);
const showAllPaired = ref(false);
const selectedMac = ref('');
const btModel = ref<string>(BT_DEVICE_MODELS[0]);
const btName = ref('');

const visiblePaired = computed(() =>
  showAllPaired.value ? pairedDevices.value : pairedDevices.value.filter((d) => d.is_divoom),
);

async function loadPaired() {
  btLoading.value = true;
  btError.value = '';
  try {
    btSupported.value = await btIsSupported();
    if (!btSupported.value) {
      pairedDevices.value = [];
      return;
    }
    pairedDevices.value = await btListPairedDevices();
    if (!selectedMac.value) {
      const firstDivoom = pairedDevices.value.find((d) => d.is_divoom);
      if (firstDivoom) selectPaired(firstDivoom);
    }
  } catch (e) {
    btError.value = t('addDevice.btLoadError', { error: String(e) });
  } finally {
    btLoading.value = false;
  }
}

function selectPaired(d: BtPairedDevice) {
  selectedMac.value = d.address;
  btModel.value = d.guessed_model || BT_DEVICE_MODELS[0];
  btName.value = d.name;
}

watch(addDialogVisible, (visible) => {
  if (visible) {
    error.value = '';
    btError.value = '';
    if (mode.value === 'bluetooth') void loadPaired();
  }
});

watch(mode, (next) => {
  error.value = '';
  btError.value = '';
  if (next === 'bluetooth' && addDialogVisible.value) void loadPaired();
});

const canSubmit = computed(() => {
  if (mode.value === 'wifi') return ipValid.value && !isAdding.value;
  return btSupported.value && Boolean(selectedMac.value) && !isAdding.value;
});

async function submit() {
  if (!canSubmit.value) return;

  if (mode.value === 'bluetooth') {
    const device = addBluetoothDevice(selectedMac.value, btModel.value, btName.value);
    ElMessage.success(t('addDevice.added', { name: device.name }));
    addDialogVisible.value = false;
    selectedMac.value = '';
    btName.value = '';
    router.push(`/device/${getDeviceRouteId(device)}`);
    return;
  }

  isAdding.value = true;
  error.value = '';
  try {
    const result = await addDeviceByIp(trimmedIp.value, model.value, name.value);
    if (result.status === 'unreachable') {
      error.value = t('addDevice.unreachable', { ip: trimmedIp.value });
      return;
    }
    ElMessage.success(
      result.status === 'exists'
        ? t('addDevice.exists', { name: result.device.name })
        : t('addDevice.added', { name: result.device.name }),
    );
    addDialogVisible.value = false;
    ip.value = '';
    name.value = '';
    router.push(`/device/${getDeviceRouteId(result.device)}`);
  } finally {
    isAdding.value = false;
  }
}
</script>

<template>
  <el-dialog v-model="addDialogVisible" :title="t('addDevice.title')" width="480px" align-center>
    <el-segmented
      v-model="mode"
      :options="[
        { label: t('addDevice.modeWifi'), value: 'wifi' },
        { label: t('addDevice.modeBluetooth'), value: 'bluetooth' },
      ]"
      block
      class="mode-switch"
    />

    <template v-if="mode === 'wifi'">
      <p class="app-muted hint">{{ t('addDevice.hint') }}</p>
      <el-form label-position="top" @submit.prevent="submit">
        <el-form-item :label="t('addDevice.ip')" :error="ip && !ipValid ? t('addDevice.ipInvalid') : ''">
          <el-input v-model="ip" placeholder="192.168.1.42" class="app-mono" autofocus clearable />
        </el-form-item>
        <el-form-item :label="t('addDevice.model')">
          <el-select v-model="model" class="full-width">
            <el-option v-for="m in DEVICE_MODELS" :key="m" :label="m" :value="m" />
          </el-select>
          <div class="field-hint">{{ t('addDevice.modelHint') }}</div>
        </el-form-item>
        <el-form-item :label="t('addDevice.name')">
          <el-input v-model="name" :placeholder="model" clearable />
        </el-form-item>
      </el-form>
      <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />
    </template>

    <template v-else>
      <el-alert
        v-if="!btSupported"
        :title="t('addDevice.btUnsupported')"
        type="info"
        :closable="false"
        show-icon
      />
      <template v-else>
        <p class="app-muted hint">{{ t('addDevice.btHint') }}</p>

        <div class="bt-list-head">
          <span class="bt-list-title">{{ t('addDevice.btPairedList') }}</span>
          <div class="bt-list-actions">
            <el-checkbox v-model="showAllPaired" size="small">
              {{ t('addDevice.btShowAll') }}
            </el-checkbox>
            <el-button
              :icon="Refresh"
              size="small"
              text
              circle
              :loading="btLoading"
              :title="t('addDevice.btRefresh')"
              @click="loadPaired"
            />
          </div>
        </div>

        <div v-loading="btLoading" class="bt-list">
          <button
            v-for="d in visiblePaired"
            :key="d.address"
            type="button"
            class="bt-item"
            :class="{ 'is-selected': selectedMac === d.address }"
            @click="selectPaired(d)"
          >
            <span class="bt-item-main">
              <span class="bt-item-name">{{ d.name }}</span>
              <span class="bt-item-mac app-mono">{{ d.address }}</span>
            </span>
            <span class="bt-item-tags">
              <el-tag v-if="d.is_connected" size="small" type="success" effect="plain">
                {{ t('addDevice.btOsConnected') }}
              </el-tag>
              <el-tag v-if="d.is_divoom" size="small" effect="plain">{{ d.guessed_model }}</el-tag>
            </span>
          </button>
          <div v-if="!btLoading && visiblePaired.length === 0" class="bt-empty app-muted">
            {{ t('addDevice.btEmpty') }}
          </div>
        </div>

        <el-form label-position="top" class="bt-form" @submit.prevent="submit">
          <el-form-item :label="t('addDevice.model')">
            <el-select v-model="btModel" class="full-width">
              <el-option
                v-for="m in BT_DEVICE_MODELS"
                :key="m"
                :label="`${m} (${btMatrixSizeForModel(m)}×${btMatrixSizeForModel(m)})`"
                :value="m"
              />
            </el-select>
          </el-form-item>
          <el-form-item :label="t('addDevice.name')">
            <el-input v-model="btName" :placeholder="btModel" clearable />
          </el-form-item>
        </el-form>

        <el-alert v-if="btError" :title="btError" type="error" :closable="false" show-icon />
      </template>
    </template>

    <template #footer>
      <el-button @click="addDialogVisible = false">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :loading="isAdding" :disabled="!canSubmit" @click="submit">
        {{ isAdding ? t('addDevice.checking') : t('addDevice.add') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.mode-switch {
  margin-bottom: 16px;
}

.hint {
  margin: 0 0 14px;
  font-size: 13px;
  line-height: 1.45;
}

.full-width {
  width: 100%;
}

.field-hint {
  width: 100%;
  margin-top: 4px;
  font-size: 12px;
  line-height: 1.4;
  color: var(--el-text-color-secondary);
}

.bt-list-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 6px;
}

.bt-list-title {
  font-size: 13px;
  font-weight: 500;
}

.bt-list-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.bt-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 180px;
  overflow-y: auto;
  padding: 6px;
  border: 1px solid var(--el-border-color-light);
  border-radius: var(--app-radius-sm);
  margin-bottom: 14px;
  min-height: 54px;
}

.bt-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  padding: 8px 10px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: var(--el-fill-color-lighter);
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition: border-color 0.15s, background-color 0.15s;
}

.bt-item:hover {
  background: var(--app-hover);
}

.bt-item.is-selected {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary-light-9);
}

.bt-item-main {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.bt-item-name {
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.bt-item-mac {
  font-size: 11px;
  color: var(--el-text-color-secondary);
}

.bt-item-tags {
  display: flex;
  gap: 4px;
  flex-shrink: 0;
}

.bt-empty {
  padding: 12px 8px;
  text-align: center;
  font-size: 12px;
  line-height: 1.4;
}

.bt-form :deep(.el-form-item) {
  margin-bottom: 12px;
}
</style>
