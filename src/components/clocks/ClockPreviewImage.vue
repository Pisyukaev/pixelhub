<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import {
  getDecodedPreview,
  isDecodingPreview,
  isDirectBrowserImageUrl,
  requestDecodedPreview,
} from '../../composables/useClockConfigCache';

const props = withDefaults(
  defineProps<{
    src?: string | null;
    alt?: string;
    fallbackLabel?: string;
    pixelated?: boolean;
  }>(),
  {
    src: '',
    alt: '',
    fallbackLabel: '',
    pixelated: false,
  },
);

const rootEl = ref<HTMLElement | null>(null);
const isNearViewport = ref(false);
let observer: IntersectionObserver | null = null;

const cleanSrc = computed(() => (props.src ?? '').trim());
const isDirect = computed(() => isDirectBrowserImageUrl(cleanSrc.value));
const decoded = computed(() => (cleanSrc.value && !isDirect.value ? getDecodedPreview(cleanSrc.value) : undefined));
const loading = computed(
  () => Boolean(cleanSrc.value && !isDirect.value && decoded.value === undefined && isDecodingPreview(cleanSrc.value)),
);
const resolvedSrc = computed(() => {
  if (!cleanSrc.value) return '';
  if (isDirect.value) return cleanSrc.value;
  return decoded.value || '';
});
const usePixelated = computed(() => props.pixelated || Boolean(cleanSrc.value && !isDirect.value));

function maybeRequestDecode() {
  if (!cleanSrc.value || isDirect.value) return;
  if (!isNearViewport.value) return;
  requestDecodedPreview(cleanSrc.value);
}

onMounted(() => {
  if (typeof IntersectionObserver === 'undefined' || !rootEl.value) {
    isNearViewport.value = true;
    maybeRequestDecode();
    return;
  }
  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        isNearViewport.value = true;
        maybeRequestDecode();
        observer?.disconnect();
        observer = null;
      }
    },
    { rootMargin: '120px' },
  );
  observer.observe(rootEl.value);
});

watch(cleanSrc, () => {
  maybeRequestDecode();
});

onBeforeUnmount(() => {
  observer?.disconnect();
  observer = null;
});
</script>

<template>
  <span ref="rootEl" class="clock-preview-img">
    <img
      v-if="resolvedSrc"
      :src="resolvedSrc"
      :alt="alt"
      loading="lazy"
      draggable="false"
      :class="{ 'is-pixelated': usePixelated }"
    />
    <span v-else-if="loading" class="clock-preview-placeholder is-loading">…</span>
    <span v-else class="clock-preview-placeholder app-mono">{{ fallbackLabel }}</span>
  </span>
</template>

<style scoped>
.clock-preview-img {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  overflow: hidden;
}

.clock-preview-img img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.clock-preview-img img.is-pixelated {
  image-rendering: pixelated;
}

.clock-preview-placeholder {
  font-size: 12px;
  color: rgba(255, 255, 255, 0.58);
  padding: 0 4px;
  text-align: center;
  user-select: none;
}

.clock-preview-placeholder.is-loading {
  opacity: 0.7;
}
</style>
