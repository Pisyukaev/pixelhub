<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';

import { DEVICE_MODELS } from '../../constants';
import { getDeviceRouteId, useDevices } from '../../composables/useDevices';
import {
  DEFAULT_DEVICE_PORT,
  formatDeviceAddress,
  isValidIpv4,
  isValidPortInput,
  parsePort,
  splitDeviceAddress,
} from '../../utils/device';

const { t } = useI18n();
const router = useRouter();
const { addDialogVisible, addDeviceByIp } = useDevices();

const ip = ref('');
const port = ref('');
const model = ref<string>(DEVICE_MODELS[0]);
const name = ref('');
const isAdding = ref(false);
const error = ref('');
const errorDetail = ref('');

const trimmedIp = computed(() => ip.value.trim());
const trimmedPort = computed(() => port.value.trim());

/** Allows entering either `192.168.1.42` + port field, or `192.168.1.42:9000` directly in the IP field. */
const parsedInput = computed(() => {
  const rawIp = trimmedIp.value;
  if (rawIp.includes(':')) {
    const idx = rawIp.indexOf(':');
    const host = rawIp.slice(0, idx);
    const inlinePortRaw = rawIp.slice(idx + 1);
    const inlinePort = idx === rawIp.lastIndexOf(':') ? parsePort(inlinePortRaw) : null;
    if (!trimmedPort.value) {
      return { host, port: inlinePort, ipValid: isValidIpv4(host) && inlinePort !== null, portValid: true };
    }
    const fieldPort = parsePort(trimmedPort.value);
    return {
      host,
      port: fieldPort,
      ipValid: isValidIpv4(host) && inlinePort !== null,
      portValid: isValidPortInput(trimmedPort.value),
    };
  }
  const fieldPort = trimmedPort.value ? parsePort(trimmedPort.value) : null;
  return {
    host: rawIp,
    port: fieldPort,
    ipValid: isValidIpv4(rawIp),
    portValid: isValidPortInput(trimmedPort.value),
  };
});

const ipValid = computed(() => parsedInput.value.ipValid);
const portValid = computed(() => parsedInput.value.portValid);
const canSubmit = computed(() => ipValid.value && portValid.value);
const resolvedAddress = computed(() => {
  const { host, port: parsedPort } = parsedInput.value;
  return formatDeviceAddress(splitDeviceAddress(host).host, parsedPort);
});

watch(addDialogVisible, (visible) => {
  if (visible) {
    error.value = '';
    errorDetail.value = '';
  }
});

async function submit() {
  if (!canSubmit.value || isAdding.value) return;
  isAdding.value = true;
  error.value = '';
  errorDetail.value = '';
  const targetAddress = resolvedAddress.value;
  try {
    const result = await addDeviceByIp(targetAddress, model.value, name.value);
    if (result.status === 'unreachable') {
      error.value = t('addDevice.unreachable', { ip: targetAddress });
      errorDetail.value = result.error ?? '';
      return;
    }
    ElMessage.success(
      result.status === 'exists' ? t('addDevice.exists', { name: result.device.name }) : t('addDevice.added', { name: result.device.name })
    );
    addDialogVisible.value = false;
    ip.value = '';
    port.value = '';
    name.value = '';
    router.push(`/device/${getDeviceRouteId(result.device)}`);
  } finally {
    isAdding.value = false;
  }
}
</script>

<template>
  <el-dialog v-model="addDialogVisible" :title="t('addDevice.title')" width="440px" align-center>
    <p class="app-muted hint">{{ t('addDevice.hint') }}</p>
    <el-form label-position="top" @submit.prevent="submit">
      <div class="address-row">
        <el-form-item :label="t('addDevice.ip')" :error="trimmedIp && !ipValid ? t('addDevice.ipInvalid') : ''" class="ip-field">
          <el-input v-model="ip" placeholder="192.168.1.42" class="app-mono" autofocus clearable />
        </el-form-item>
        <el-form-item :label="t('addDevice.port')" :error="trimmedPort && !portValid ? t('addDevice.portInvalid') : ''" class="port-field">
          <el-input v-model="port" :placeholder="String(DEFAULT_DEVICE_PORT)" class="app-mono" clearable />
        </el-form-item>
      </div>
      <div class="field-hint address-hint">{{ t('addDevice.portHint') }}</div>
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
    <el-alert v-if="error" :title="error" :description="errorDetail || undefined" type="error" :closable="false" show-icon />
    <template #footer>
      <el-button @click="addDialogVisible = false">{{ t('common.cancel') }}</el-button>
      <el-button type="primary" :loading="isAdding" :disabled="!canSubmit" @click="submit">
        {{ isAdding ? t('addDevice.checking') : t('addDevice.add') }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.hint {
  margin: 0 0 16px;
  font-size: 13px;
}

.address-row {
  display: flex;
  gap: 12px;
}

.ip-field {
  flex: 1;
  min-width: 0;
}

.port-field {
  width: 110px;
  flex-shrink: 0;
}

.address-hint {
  margin-top: -10px;
  margin-bottom: 18px;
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
</style>
