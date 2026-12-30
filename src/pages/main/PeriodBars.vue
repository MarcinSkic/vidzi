<script setup lang="ts">
import type { Measure } from '@/lib/measure'
import type { DayRange, PeriodBar } from '@/lib/periods'
import type { Period } from '@/types/query'
import { computed } from 'vue'
import { chartScale } from '@/lib/chartScale'
import { formatMeasure, MEASURE_COLUMN, playsText } from '@/lib/measure'
import { formatDuration } from '@/lib/time'
import ValueBar from './ValueBar.vue'

// The bars of the chart with their scale. Plain elements placed in percent of the scale, so they
// need no measuring when the window is resized.
const props = defineProps<{
  /** At least one. */
  bars: PeriodBar[]
  level: Period
  measure: Measure
}>()

const emit = defineEmits<{
  select: [days: DayRange]
}>()

const column = computed(() => MEASURE_COLUMN[props.measure])
const scale = computed(() => chartScale(Math.max(...props.bars.map(bar => bar[column.value])), props.measure))
const ticks = computed(() => scale.value.ticks.map(tick => ({
  label: tick.label,
  left: `${tick.value / scale.value.max * 100}%`,
})))

function valueText(bar: PeriodBar): string {
  return bar.count === 0
    ? '0'
    : formatMeasure(bar[column.value], props.measure)
}

function description(bar: PeriodBar): string {
  return `${bar.name}: ${playsText(bar.count)}, ${formatDuration(bar.totalScrobbleDuration)}`
}
</script>

<template>
  <!-- `left-21` / `ml-21`: the labels (`w-18`) and the gap after them. On the right there is room
    for half of the last number of the scale. -->
  <div class="text-xs">
    <div class="relative isolate pr-4">
      <div aria-hidden="true" class="absolute inset-y-0 right-4 left-21">
        <span class="absolute inset-y-0 left-0 border-l" />
        <span
          v-for="tick in ticks"
          :key="tick.left"
          class="absolute inset-y-0 border-l border-dashed"
          :style="{ left: tick.left }"
        />
      </div>
      <!-- The focused one goes above its neighbours, which would cover its ring. -->
      <button
        v-for="bar in bars"
        :key="bar.period"
        type="button"
        class="relative flex w-full cursor-pointer items-center gap-3 rounded-sm hover:bg-muted/50 focus-visible:z-10 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        :class="level === 'day' ? 'h-5.5' : 'h-7.5'"
        :title="description(bar)"
        :aria-label="description(bar)"
        @click="emit('select', bar.days)"
      >
        <span class="w-18 shrink-0 text-right whitespace-nowrap text-muted-foreground tabular-nums">{{ bar.label }}</span>
        <ValueBar
          class="min-w-0 flex-1"
          :class="[
            level === 'day' ? 'h-4.5 leading-4.5' : 'h-6 leading-6',
            { 'text-muted-foreground': bar.count === 0 },
          ]"
          :share="bar[column] / scale.max"
        >
          {{ valueText(bar) }}
        </ValueBar>
      </button>
    </div>
    <div aria-hidden="true" class="mr-4 ml-21 text-center leading-5 text-muted-foreground">
      <div class="relative mt-1 h-5 tabular-nums">
        <span v-for="tick in ticks" :key="tick.left" class="absolute -translate-x-1/2" :style="{ left: tick.left }">
          {{ tick.label }}
        </span>
      </div>
      {{ scale.title }}
    </div>
  </div>
</template>
