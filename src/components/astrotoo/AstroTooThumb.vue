<script setup lang="ts">
import { onMounted, ref, watch } from 'vue';
import { ASTROTOO_CANVAS_SIZE } from '../../constants';
import type { SavedAstroTooWatchface } from '../../types/astrotoo';
import { loadAstroTooAsset, type LoadedAstroTooAsset } from '../../utils/astrotooAssets';
import { drawAstroTooItems } from '../../utils/astrotooRender';
import { loadScreenImage } from '../../utils/screenRender';

const props = withDefaults(
  defineProps<{
    watchface: SavedAstroTooWatchface;
    size?: number;
  }>(),
  { size: 56 },
);

const canvasRef = ref<HTMLCanvasElement | null>(null);
let loadedBg: HTMLImageElement | null = null;
let bgKey = '';

async function paint() {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const wf = props.watchface;
  const key = wf.backgroundImage ? `${wf.backgroundImage.type}:${wf.backgroundImage.source}` : '';
  if (key !== bgKey) {
    bgKey = key;
    if (!wf.backgroundImage) {
      loadedBg = null;
    } else {
      try {
        const img = await loadScreenImage(wf.backgroundImage);
        if (bgKey !== key) return;
        loadedBg = img;
      } catch {
        if (bgKey !== key) return;
        loadedBg = null;
      }
    }
  }

  const s = ASTROTOO_CANVAS_SIZE;
  ctx.clearRect(0, 0, s, s);
  ctx.fillStyle = wf.backgroundColor || '#0f1219';
  ctx.fillRect(0, 0, s, s);

  if (loadedBg) {
    const ratio = Math.max(s / loadedBg.naturalWidth, s / loadedBg.naturalHeight);
    const w = loadedBg.naturalWidth * ratio;
    const h = loadedBg.naturalHeight * ratio;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(loadedBg, (s - w) / 2, (s - h) / 2, w, h);
  }

  const assetsByIndex = new Map<number, LoadedAstroTooAsset>();
  await Promise.all(
    wf.items.map(async (item, idx) => {
      if (!item.localAsset) return;
      try {
        assetsByIndex.set(idx, await loadAstroTooAsset(item.localAsset));
      } catch {
        // Ignore broken element asset in thumbnail.
      }
    }),
  );

  drawAstroTooItems(ctx, wf.items, new Date(), null, assetsByIndex, 0);
}

onMounted(() => void paint());
watch(() => props.watchface, () => void paint(), { deep: true });
</script>

<template>
  <canvas
    ref="canvasRef"
    :width="ASTROTOO_CANVAS_SIZE"
    :height="ASTROTOO_CANVAS_SIZE"
    class="astrotoo-thumb"
    :style="{ width: `${size}px`, height: `${size}px` }"
  />
</template>

<style scoped>
.astrotoo-thumb {
  display: block;
  border-radius: 8px;
  background: var(--app-screen-bezel);
  flex-shrink: 0;
}
</style>
