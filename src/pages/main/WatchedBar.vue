<script setup lang="ts">
import type { WatchedProgress } from '@/types/status'
import { computed } from 'vue'
import { markerLeft, placeText, segmentStyle, watchedPercent } from './scrobbleDisplay'

const props = defineProps<{
  progress: WatchedProgress
  /** Seconds. */
  total: number | null
}>()

const percent = computed(() => watchedPercent(props.progress.ranges))
const positionText = computed(() => `Position: ${placeText(props.progress.position, props.total)}`)
const thresholdText = computed(() => props.progress.scrobbleAt === null
  ? null
  : `Counts as a scrobble at ${placeText(props.progress.scrobbleAt, props.total)}, if played on without seeking`)
</script>

<template>
  <div class="relative">
    <div
      class="relative h-2 overflow-hidden rounded-full bg-secondary"
      role="progressbar"
      aria-label="Watched part of the file"
      aria-valuemin="0"
      aria-valuemax="100"
      :aria-valuenow="percent"
      :aria-valuetext="`${percent}%`"
    >
      <!-- They have no id: a part grows, and two become one when the gap between them is filled. -->
      <div
        v-for="(range, index) in progress.ranges"
        :key="index"
        class="absolute inset-y-0 bg-primary"
        :style="segmentStyle(range)"
      />
    </div>
    <template v-if="progress.scrobbleAt !== null && thresholdText !== null">
      <!-- The line has the colour of the watched parts; the gaps beside it separate the two. -->
      <div
        class="absolute -inset-y-1 box-content w-0.5 -translate-x-1/2 border-x-2 border-background bg-primary"
        :style="{ left: markerLeft(progress.scrobbleAt, 3) }"
      />
      <!-- Wider than the line, so it is easy to hover. -->
      <div
        class="absolute -inset-y-1 w-4 -translate-x-1/2"
        :style="{ left: markerLeft(progress.scrobbleAt, 8) }"
        role="img"
        :aria-label="thresholdText"
        :title="thresholdText"
      />
    </template>
    <!-- A hollow circle, so that it differs from the line and is visible on a watched part too. -->
    <div
      class="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-primary bg-background ring-2 ring-background"
      :style="{ left: markerLeft(progress.position, 6) }"
      role="img"
      :aria-label="positionText"
      :title="positionText"
    />
  </div>
</template>
