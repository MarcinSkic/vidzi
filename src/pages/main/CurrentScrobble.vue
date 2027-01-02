<script setup lang="ts">
import type { ScrobbleModel } from '@/types/scrobbles'
import type { ShownOnDiscord, WatchedProgress } from '@/types/status'
import { CircleCheck } from '@lucide/vue'
import { useElementSize } from '@vueuse/core'
import { computed, useTemplateRef } from 'vue'
import CoverImage from './CoverImage.vue'
import { missingText, progressText, scrobbleLines } from './scrobbleDisplay'
import WatchedBar from './WatchedBar.vue'

const props = defineProps<{
  scrobble: ScrobbleModel
  discord: ShownOnDiscord | null
  /** Seconds. */
  watched: number | null
  total: number | null
  /** The bar; null when there is none. */
  progress: WatchedProgress | null
  isSaved: boolean
}>()

defineSlots<{
  /** At the end of the title line; not higher than the line, or it raises the card. */
  titleEnd?: () => unknown
}>()

const lines = computed(() => scrobbleLines(props.scrobble, props.discord))
const missing = computed(() => props.progress === null
  ? null
  : missingText(props.progress))

// The cover is a square as high as the text. CSS alone cannot make its width follow a height that is
// not fixed, and the picture must never make the card higher.
const { height: textHeight } = useElementSize(useTemplateRef('text'))
</script>

<template>
  <div class="flex items-start gap-3">
    <!-- `key`: a cover that could not be downloaded is tried once more with every scrobble. All
         episodes of a folder have the same address, so it would not be tried again otherwise. -->
    <CoverImage
      v-if="textHeight > 0"
      :key="scrobble.id"
      :cover-url="discord?.coverUrl ?? null"
      class="border"
      :style="{ width: `${textHeight}px`, height: `${textHeight}px` }"
    />
    <div ref="text" class="flex min-w-0 flex-1 flex-col gap-2">
      <div>
        <div class="flex items-center gap-3">
          <p class="min-w-0 flex-1 truncate font-medium" :title="lines.tooltip">
            {{ lines.title }}
          </p>
          <slot name="titleEnd" />
        </div>
        <p v-if="lines.detail !== null" class="truncate text-sm" :title="lines.detail">
          {{ lines.detail }}
        </p>
      </div>
      <WatchedBar v-if="progress !== null" :progress="progress" :total="total" />
      <p class="flex items-center gap-1 text-sm tabular-nums text-muted-foreground">
        <span class="shrink-0">{{ progressText(watched, total) }}</span>
        <CircleCheck v-if="isSaved" class="size-4 text-green-600" aria-label="Saved" />
        <!-- In the same line and cut when it does not fit, so the card keeps its height. -->
        <span v-if="missing !== null" class="min-w-0 truncate" :title="missing">· {{ missing }}</span>
      </p>
    </div>
  </div>
</template>
