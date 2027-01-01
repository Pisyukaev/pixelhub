<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { ElMessage } from 'element-plus';
import { Key } from '@element-plus/icons-vue';

import SettingRow from '../ui/SettingRow.vue';
import { getLocalToken, isValidLocalToken, saveLocalToken } from '../../utils/localToken';

const props = defineProps<{ deviceIp: string }>();

const emit = defineEmits<{
  saved: [token: string];
}>();

const { t } = useI18n();

const tokenInput = ref('');
const savedToken = ref('');
const isSavingToken = ref(false);

watch(
  () => props.deviceIp,
  (ip) => {
    savedToken.value = ip ? getLocalToken(ip) : '';
    tokenInput.value = savedToken.value;
  },
  { immediate: true },
);

const tokenInvalid = computed(() => tokenInput.value.trim() !== '' && !isValidLocalToken(tokenInput.value.trim()));
const tokenChanged = computed(() => tokenInput.value.trim() !== savedToken.value);

async function storeToken(value: string) {
  if (!props.deviceIp) return;
  isSavingToken.value = true;
  try {
    await saveLocalToken(props.deviceIp, value);
    savedToken.value = value.trim();
    tokenInput.value = savedToken.value;
    ElMessage.success(savedToken.value ? t('control.tokenSaved') : t('control.tokenCleared'));
    emit('saved', savedToken.value);
  } catch (e) {
    ElMessage.error(t('control.tokenInvalid'));
    console.error('Failed to save LocalToken:', e);
  } finally {
    isSavingToken.value = false;
  }
}
</script>

<template>
  <section class="app-card">
    <div class="app-card-header">
      <span class="app-card-title">{{ t('control.access') }}</span>
    </div>
    <div class="app-card-body">
      <SettingRow :icon="Key" :title="t('control.token')" :description="t('control.tokenDesc')" stacked>
        <div class="token">
          <el-input v-model="tokenInput" type="password" show-password inputmode="numeric" maxlength="10"
            autocomplete="off" :placeholder="t('control.tokenPlaceholder')" :class="{ 'is-error': tokenInvalid }"
            @keyup.enter="!tokenInvalid && tokenChanged && storeToken(tokenInput)" />
          <el-button type="primary" :disabled="tokenInvalid || !tokenChanged" :loading="isSavingToken"
            @click="storeToken(tokenInput)">
            {{ t('control.tokenSave') }}
          </el-button>
          <el-button v-if="savedToken" :disabled="isSavingToken" @click="storeToken('')">
            {{ t('control.tokenClear') }}
          </el-button>
        </div>
        <div v-if="tokenInvalid" class="token-error">{{ t('control.tokenInvalid') }}</div>
      </SettingRow>
    </div>
  </section>
</template>

<style scoped>
.token {
  display: flex;
  gap: 8px;
}

.token .el-input {
  flex: 1;
}

.token .is-error :deep(.el-input__wrapper) {
  box-shadow: 0 0 0 1px var(--el-color-danger) inset;
}

.token-error {
  margin-top: 6px;
  font-size: 12px;
  color: var(--el-color-danger);
}
</style>
