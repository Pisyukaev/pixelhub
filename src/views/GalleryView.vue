<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useRoute } from 'vue-router';

import ClockGallery from '../components/clocks/ClockGallery.vue';
import { astrotooGetClockInfo } from '../api/astrotoo';
import { getActiveClockId } from '../api/clockStore';
import { isAstroToo, isTimesGate, useDevices } from '../composables/useDevices';
import {
  refreshDeviceDials,
  useDeviceScreensNow,
  useGalleryScreenIndex,
} from '../composables/useDeviceScreensNow';
import { parseDeviceIp } from '../utils/device';

const route = useRoute();
const { findByRouteId } = useDevices();

const routeId = computed(() => route.params.id as string);
const deviceIp = computed(() => parseDeviceIp(routeId.value) ?? '');
const device = computed(() => findByRouteId(routeId.value));
const isAstroTooDevice = computed(() => isAstroToo(device.value));
const isTimesGateDevice = computed(() => isTimesGate(device.value));

// Reuses the shared feed already polled by DeviceScreensNow above the tabs.
const { dials: tgDials } = useDeviceScreensNow(deviceIp);
const selectedLcdIndex = useGalleryScreenIndex(deviceIp);
const tgActiveScreenClocks = computed(() =>
  isTimesGateDevice.value && tgDials.value
    ? tgDials.value.screens.map((s) => s.clock_id)
    : [],
);
const tgLcdIndependence = computed(() =>
  isTimesGateDevice.value ? (tgDials.value?.independence ?? null) : null,
);

const activeClockId = ref(0);

async function loadActiveClock() {
  if (!deviceIp.value || isTimesGateDevice.value) {
    activeClockId.value = 0;
    return;
  }
  try {
    if (isAstroTooDevice.value) {
      const info = await astrotooGetClockInfo(deviceIp.value, device.value?.device_id);
      activeClockId.value = info.clock_id ?? 0;
    } else {
      activeClockId.value = (await getActiveClockId(deviceIp.value)) ?? 0;
    }
  } catch {
    activeClockId.value = 0;
  }
}

function handleSelected(clockId: number) {
  if (isTimesGateDevice.value) {
    window.setTimeout(() => refreshDeviceDials(deviceIp.value), 600);
  } else {
    activeClockId.value = clockId;
  }
}

onMounted(() => {
  void loadActiveClock();
});

watch([deviceIp, isAstroTooDevice, isTimesGateDevice], () => {
  void loadActiveClock();
});
</script>

<template>
  <ClockGallery
    v-if="device && deviceIp"
    :device="device"
    :device-ip="deviceIp"
    :active-clock-id="activeClockId"
    :active-screen-clocks="tgActiveScreenClocks"
    :lcd-index="selectedLcdIndex"
    :lcd-independence="tgLcdIndependence"
    @selected="handleSelected"
  />
</template>
