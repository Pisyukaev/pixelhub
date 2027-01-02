<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { ASTROTOO_CANVAS_SIZE } from '../../constants';
import type { AstroTooClockItem } from '../../types/astrotoo';
import type { ScreenImage } from '../../types/screen';
import {
  assetCacheKey,
  isAstroTooRotatingDisp,
  loadAstroTooAsset,
  type LoadedAstroTooAsset,
} from '../../utils/astrotooAssets';
import { drawAstroTooItems } from '../../utils/astrotooRender';
import { loadScreenImage } from '../../utils/screenRender';

const props = withDefaults(
  defineProps<{
    backgroundColor: string;
    backgroundImage?: ScreenImage;
    items: AstroTooClockItem[];
    selectedIndex?: number | null;
    scale?: number;
  }>(),
  {
    selectedIndex: null,
    scale: 320,
  },
);

const emit = defineEmits<{
  'select-item': [index: number | null];
  'update:item-position': [index: number, x: number, y: number];
}>();

const canvasRef = ref<HTMLCanvasElement | null>(null);
let loadedBg: HTMLImageElement | null = null;
let bgKey = '';
const assetsByIndex = new Map<number, LoadedAstroTooAsset>();
let assetsSeq = 0;
let startTimeMs = performance.now();
let clockTimer: number | undefined;
let rafId: number | undefined;
let dragState: { idx: number; startX: number; startY: number; origX: number; origY: number } | null = null;

function needsAnimationLoop(): boolean {
  for (const item of props.items) {
    if (isAstroTooRotatingDisp(item.disp)) return true;
  }
  for (const asset of assetsByIndex.values()) {
    if (asset.frames.length > 1) return true;
  }
  return false;
}

function paint(elapsedMs = performance.now() - startTimeMs) {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const size = ASTROTOO_CANVAS_SIZE;
  ctx.clearRect(0, 0, size, size);
  ctx.fillStyle = props.backgroundColor || '#0f1219';
  ctx.fillRect(0, 0, size, size);

  if (loadedBg) {
    const ratio = Math.max(size / loadedBg.naturalWidth, size / loadedBg.naturalHeight);
    const w = loadedBg.naturalWidth * ratio;
    const h = loadedBg.naturalHeight * ratio;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(loadedBg, (size - w) / 2, (size - h) / 2, w, h);
  }

  drawAstroTooItems(ctx, props.items, new Date(), props.selectedIndex, assetsByIndex, elapsedMs);
}

function stopLoops() {
  if (clockTimer !== undefined) {
    window.clearInterval(clockTimer);
    clockTimer = undefined;
  }
  if (rafId !== undefined) {
    window.cancelAnimationFrame(rafId);
    rafId = undefined;
  }
}

function syncLoop() {
  stopLoops();
  if (needsAnimationLoop()) {
    const tick = (ts: number) => {
      paint(ts - startTimeMs);
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
  } else {
    clockTimer = window.setInterval(() => paint(), 1000);
  }
}

async function refreshBackground() {
  const img = props.backgroundImage;
  const key = img ? `${img.type}:${img.source}` : '';
  if (key === bgKey) {
    paint();
    return;
  }
  bgKey = key;
  if (!img) {
    loadedBg = null;
    paint();
    return;
  }
  try {
    const el = await loadScreenImage(img);
    if (bgKey === key) {
      loadedBg = el;
      paint();
    }
  } catch {
    if (bgKey === key) {
      loadedBg = null;
      paint();
    }
  }
}

async function refreshItemAssets() {
  const seq = ++assetsSeq;
  const next = new Map<number, LoadedAstroTooAsset>();
  const uniqueLoads = new Map<string, Promise<LoadedAstroTooAsset | null>>();

  await Promise.all(
    props.items.map(async (item, idx) => {
      if (!item.localAsset) return;
      const key = assetCacheKey(item.localAsset);
      let p = uniqueLoads.get(key);
      if (!p) {
        p = loadAstroTooAsset(item.localAsset).catch(() => null);
        uniqueLoads.set(key, p);
      }
      const loaded = await p;
      if (loaded) next.set(idx, loaded);
    }),
  );

  if (seq !== assetsSeq) return;
  assetsByIndex.clear();
  for (const [idx, asset] of next) assetsByIndex.set(idx, asset);
  syncLoop();
  paint();
}

function toCanvasCoords(e: PointerEvent): { x: number; y: number } {
  const canvas = canvasRef.value!;
  const rect = canvas.getBoundingClientRect();
  return {
    x: ((e.clientX - rect.left) / rect.width) * ASTROTOO_CANVAS_SIZE,
    y: ((e.clientY - rect.top) / rect.height) * ASTROTOO_CANVAS_SIZE,
  };
}

function hitTest(x: number, y: number): number | null {
  const ordered = props.items
    .map((item, idx) => ({ item, idx }))
    .sort((a, b) => b.item.hier - a.item.hier || b.idx - a.idx);
  for (const { item, idx } of ordered) {
    if (x >= item.x && x <= item.x + item.w && y >= item.y && y <= item.y + item.h) {
      return idx;
    }
  }
  return null;
}

function onPointerDown(e: PointerEvent) {
  const pt = toCanvasCoords(e);
  const hit = hitTest(pt.x, pt.y);
  emit('select-item', hit);
  if (hit === null) return;
  const item = props.items[hit];
  dragState = { idx: hit, startX: pt.x, startY: pt.y, origX: item.x, origY: item.y };
  canvasRef.value?.setPointerCapture(e.pointerId);
}

function onPointerMove(e: PointerEvent) {
  if (!dragState) return;
  const pt = toCanvasCoords(e);
  const nx = Math.round(dragState.origX + (pt.x - dragState.startX));
  const ny = Math.round(dragState.origY + (pt.y - dragState.startY));
  emit('update:item-position', dragState.idx, nx, ny);
}

function onPointerUp(e: PointerEvent) {
  if (!dragState) return;
  try {
    canvasRef.value?.releasePointerCapture(e.pointerId);
  } catch {
    // Ignore if pointer capture was already released.
  }
  dragState = null;
}

onMounted(() => {
  startTimeMs = performance.now();
  void refreshBackground();
  void refreshItemAssets();
  syncLoop();
  paint();
});

onBeforeUnmount(() => {
  stopLoops();
});

watch(() => props.backgroundImage, () => void refreshBackground(), { deep: true });
watch(
  () => props.items.map((it) => (it.localAsset ? assetCacheKey(it.localAsset) : '')).join('|'),
  () => void refreshItemAssets(),
);
watch(
  () => [props.backgroundColor, props.items, props.selectedIndex],
  () => {
    syncLoop();
    paint();
  },
  { deep: true },
);
</script>

<template>
  <div class="astrotoo-bezel" :style="{ width: `${scale}px`, height: `${scale}px` }">
    <canvas
      ref="canvasRef"
      :width="ASTROTOO_CANVAS_SIZE"
      :height="ASTROTOO_CANVAS_SIZE"
      class="astrotoo-canvas"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerUp"
    />
  </div>
</template>

<style scoped>
.astrotoo-bezel {
  border-radius: 22px;
  overflow: hidden;
  background: var(--app-screen-bezel);
  box-shadow:
    inset 0 0 0 1px rgba(255, 255, 255, 0.08),
    0 14px 36px rgba(0, 0, 0, 0.28);
  flex-shrink: 0;
  touch-action: none;
}

.astrotoo-canvas {
  display: block;
  width: 100%;
  height: 100%;
  cursor: move;
}
</style>
