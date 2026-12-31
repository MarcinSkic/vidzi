<script setup lang="ts">
import type { ScrobbleModel } from '@/types/scrobbles'
import type { ShownOnDiscord } from '@/types/status'
import { CircleCheck } from '@lucide/vue'
import { useElementSize } from '@vueuse/core'
import { computed, useTemplateRef } from 'vue'
import { Progress } from '@/components/ui/progress'
import CoverImage from './CoverImage.vue'
import { progressPercent, progressText, scrobbleLines } from './scrobbleDisplay'

const props = defineProps<{
  scrobble: ScrobbleModel
  discord: ShownOnDiscord | null
  /** Seconds. */
  watched: number | null
  total: number | null
  isSaved: boolean
  /** Which share of the file has to be played, as a fraction (0.7). */
  requiredShare: number
}>()

defineSlots<{
  /** At the end of the title line; not higher than the line, or it raises the card. */
  titleEnd?: () => unknown
}>()

const lines = computed(() => scrobbleLines(props.scrobble, props.discord))
const percent = computed(() => progressPercent(props.watched, props.total))

/** Where on the bar the file starts to count, 0–100. */
const thresholdPercent = computed(() => props.requiredShare * 100)
// One decimal at most: 0.57 * 100 is 56.99999999999999.
const thresholdText = computed(() => `Counts as a scrobble at ${Math.round(thresholdPercent.value * 10) / 10}%`)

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
      <div v-if="percent !== null" class="relative">
        <Progress :model-value="percent" class="h-2" />
        <!-- The line has the colour of the filled part; the gaps beside it separate the two. Both
             elements are centred on the threshold; `clamp` by half their width keeps them on the bar. -->
        <div
          class="absolute -inset-y-1 box-content w-0.5 -translate-x-1/2 border-x-2 border-background bg-primary"
          :style="{ left: `clamp(3px, ${thresholdPercent}%, 100% - 3px)` }"
        />
        <!-- Wider than the line, so it is easy to hover. -->
        <div
          class="absolute -inset-y-1 w-4 -translate-x-1/2"
          :style="{ left: `clamp(8px, ${thresholdPercent}%, 100% - 8px)` }"
          role="img"
          :aria-label="thresholdText"
          :title="thresholdText"
        />
      </div>
      <p class="flex items-center gap-1 text-sm tabular-nums text-muted-foreground">
        {{ progressText(watched, total) }}
        <CircleCheck v-if="isSaved" class="size-4 text-green-600" aria-label="Saved" />
      </p>
    </div>
  </div>
</template>
