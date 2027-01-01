<script setup lang="ts">
import { computed } from 'vue';
import { useRoute } from 'vue-router';
import { useI18n } from 'vue-i18n';
import ScreenManager from '../components/times-gate/ScreenManager.vue';
import AstroTooWatchfaceManager from '../components/astrotoo/AstroTooWatchfaceManager.vue';
import { isAstroToo, useDevices } from '../composables/useDevices';
import { parseDeviceIp } from '../utils/device';

const route = useRoute();
const { t } = useI18n();
const { findByRouteId } = useDevices();

const deviceId = computed(() => route.params.id as string);
const deviceIp = computed(() => parseDeviceIp(deviceId.value));
const device = computed(() => findByRouteId(deviceId.value));
const isAstroTooDevice = computed(() => isAstroToo(device.value));
</script>

<template>
  <AstroTooWatchfaceManager v-if="isAstroTooDevice && device && deviceIp" :device="device" :device-ip="deviceIp" />
  <ScreenManager v-else-if="deviceIp" :device-id="deviceId" :device-ip="deviceIp" />
  <el-alert v-else :title="t('displaySettings.timesGateOnly')" type="info" :closable="false" show-icon />
</template>
