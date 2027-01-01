<script setup lang="ts">
import type { DayRange } from '@/lib/periods'
import { ArrowUp, ChevronLeft, ChevronRight } from '@lucide/vue'
import { computed, ref, useTemplateRef } from 'vue'
import { Button } from '@/components/ui/button'
import { averageText, formatMeasure, MEASURE_COLUMN, playsText } from '@/lib/measure'
import { averageDays, chartRange, higherRange, periodBars, rangeLabel, shiftLabel, shiftRange } from '@/lib/periods'
import { readStored, writeStored } from '@/lib/storage'
import { useStatsStore } from '@/stores/stats'
import PeriodBars from './PeriodBars.vue'

const emit = defineEmits<{
  /** Local days to show; `null` = everything. */
  select: [days: DayRange | null]
}>()

const OPEN_STORAGE_KEY = 'chartOpen'

const stats = useStatsStore()
const heading = useTemplateRef('heading')

// Matters only in a narrow window; in a wide one CSS always shows the chart.
const isOpen = ref(readStored(OPEN_STORAGE_KEY) === 'true')

function toggleOpen(): void {
  isOpen.value = !isOpen.value
  writeStored(OPEN_STORAGE_KEY, String(isOpen.value))
}

/** `null` until the first load succeeds. Everything comes from one load, so it always fits together. */
const chart = computed(() => {
  const loaded = stats.periods
  if (loaded === null)
    return null

  const range = chartRange(loaded.filters, loaded.today)
  return {
    label: rangeLabel(range),
    level: loaded.level,
    bars: periodBars(range, loaded.level, loaded.periods, loaded.today),
    undated: loaded.undated,
    averageDays: averageDays(range, loaded.firstDay, loaded.today),
    previous: shiftRange(range, -1, loaded.today),
    previousLabel: shiftLabel(range, -1),
    next: shiftRange(range, 1, loaded.today),
    nextLabel: shiftLabel(range, 1),
    higher: higherRange(range),
  }
})

const totalText = computed(() => {
  const column = MEASURE_COLUMN[stats.measure]
  const total = (chart.value?.bars ?? []).reduce((sum, bar) => sum + bar[column], 0)
  const text = stats.measure === 'plays'
    ? playsText(total)
    : `${formatMeasure(total, 'time')} watched`
  const days = chart.value?.averageDays ?? null
  return days === null || total === 0
    ? text
    : `${text} · ${averageText(total, days, stats.measure)}`
})

const undatedText = computed(() => {
  const undated = chart.value?.undated ?? 0
  if (undated === 0)
    return null
  return undated === 1
    ? '1 scrobble without a date is not in the chart.'
    : `${undated.toLocaleString('en')} scrobbles without a date are not in the chart.`
})

/** For the buttons that disappear with the range they belong to: the focus would be lost. */
function selectFromHeading(days: DayRange | null): void {
  heading.value?.focus({ preventScroll: true })
  emit('select', days)
}

function selectShifted(days: DayRange | null): void {
  // Here `null` means there is nowhere to go, not everything.
  if (days !== null)
    emit('select', days)
}
</script>

<template>
  <!-- It scrolls together with its padding, so the focus rings inside are not cut off. -->
  <section
    aria-label="Scrobbles by date"
    class="min-w-0 rounded-lg border text-sm wide:sticky wide:top-4 wide:max-h-[calc(100vh-2rem)] wide:overflow-y-auto wide:[scrollbar-width:thin]"
  >
    <button
      type="button"
      class="flex h-11 w-full cursor-pointer items-center gap-2 rounded-lg px-4 hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none wide:hidden"
      :aria-expanded="isOpen"
      aria-controls="period-chart"
      @click="toggleOpen"
    >
      <ChevronRight class="size-4 shrink-0" :class="{ 'rotate-90': isOpen }" />
      <span class="font-semibold">Chart</span>
      <span v-if="chart" class="truncate text-muted-foreground tabular-nums">{{ chart.label }}, {{ totalText }}</span>
    </button>

    <div id="period-chart" class="flex-col gap-3 p-4 wide:flex" :class="isOpen ? 'flex' : 'hidden'">
      <template v-if="chart">
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            size="icon-sm"
            :aria-label="chart.previousLabel"
            :title="chart.previousLabel"
            :disabled="chart.previous === null"
            @click="selectShifted(chart.previous)"
          >
            <ChevronLeft />
          </Button>
          <h2
            ref="heading"
            tabindex="-1"
            class="min-w-0 flex-1 rounded-sm text-center text-base font-semibold focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
          >
            {{ chart.label }}
          </h2>
          <Button
            variant="outline"
            size="icon-sm"
            :aria-label="chart.nextLabel"
            :title="chart.nextLabel"
            :disabled="chart.next === null"
            @click="selectShifted(chart.next)"
          >
            <ChevronRight />
          </Button>
        </div>
        <div class="flex min-h-9 items-center justify-between gap-2">
          <Button v-if="chart.higher" variant="outline" size="sm" @click="selectFromHeading(chart.higher.days)">
            <ArrowUp />
            {{ chart.higher.label }}
          </Button>
          <span class="ml-auto text-muted-foreground tabular-nums">{{ totalText }}</span>
        </div>
        <PeriodBars
          v-if="chart.bars.length > 0"
          :bars="chart.bars"
          :level="chart.level"
          :measure="stats.measure"
          @select="selectFromHeading"
        />
        <p v-else class="py-6 text-center text-muted-foreground">
          No results.
        </p>
        <p v-if="undatedText" class="text-muted-foreground">
          {{ undatedText }}
        </p>
      </template>
      <p v-else class="py-6 text-center text-muted-foreground">
        {{ stats.isLoading ? 'Loading…' : 'No results.' }}
      </p>
    </div>
  </section>
</template>
