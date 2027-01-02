<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue';
import type { AgentState, MascotPackId } from '../../types/assistant';
import {
  drawMascotSprite,
  MASCOT_FRAME_COUNT,
  MASCOT_FRAME_DELAY_MS,
} from '../../utils/assistantMascots';

const props = withDefaults(
  defineProps<{
    packId: MascotPackId;
    state: AgentState;
    size?: number;
    animated?: boolean;
    drawBackdrop?: boolean;
    drawBorder?: boolean;
  }>(),
  {
    size: 64,
    animated: true,
    drawBackdrop: true,
    drawBorder: true,
  },
);

const canvasRef = ref<HTMLCanvasElement | null>(null);
let frame = 0;
let timer: number | undefined;

function render() {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  drawMascotSprite(ctx, props.packId, props.state, frame, 0, 0, canvas.width, {
    drawBackdrop: props.drawBackdrop,
    drawBorder: props.drawBorder,
  });
}

function startTimer() {
  stopTimer();
  if (!props.animated) return;
  timer = window.setInterval(() => {
    frame = (frame + 1) % MASCOT_FRAME_COUNT;
    render();
  }, MASCOT_FRAME_DELAY_MS);
}

function stopTimer() {
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

watch(() => [props.packId, props.state, props.drawBackdrop, props.drawBorder, props.size], render);
watch(() => props.animated, () => {
  if (!props.animated) frame = 0;
  render();
  startTimer();
});

onMounted(() => {
  render();
  startTimer();
});

onUnmounted(stopTimer);
</script>

<template>
  <canvas
    ref="canvasRef"
    :width="size"
    :height="size"
    class="mascot-canvas"
    :style="{ width: `${size}px`, height: `${size}px` }"
  />
</template>

<style scoped>
.mascot-canvas {
  display: block;
  border-radius: 8px;
  image-rendering: pixelated;
  flex-shrink: 0;
}
</style>
