<script setup lang="ts">
import { onMounted, ref, watch } from 'vue';
import { astrotooGetScreenSnapshot } from '../../api/astrotoo';

const props = defineProps<{
  deviceIp: string;
  deviceId: number | null;
}>();

const snapshot = ref<string | null>(null);

async function loadSnapshot() {
  try {
    snapshot.value = await astrotooGetScreenSnapshot(props.deviceIp, props.deviceId);
  } catch {
    snapshot.value = null;
  }
}

onMounted(loadSnapshot);
watch(() => props.deviceIp, loadSnapshot);
</script>

<template>
  <div class="astrotoo-card-screen">
    <img v-if="snapshot" :src="snapshot" alt="AstroToo" draggable="false" />
    <span v-else class="astrotoo-placeholder" />
  </div>
</template>

<style scoped>
.astrotoo-card-screen {
  width: 76px;
  height: 76px;
  border-radius: 12px;
  overflow: hidden;
  background-color: #1a1c22;
  background-image: radial-gradient(rgba(255, 255, 255, 0.14) 1px, transparent 1.2px);
  background-size: 6px 6px;
  box-shadow:
    inset 0 0 0 1px rgba(255, 255, 255, 0.08),
    0 6px 18px rgba(0, 0, 0, 0.35);
}

.astrotoo-card-screen img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.astrotoo-placeholder {
  display: block;
  width: 100%;
  height: 100%;
}
</style>
