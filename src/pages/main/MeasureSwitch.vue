<script setup lang="ts">
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { measureSchema } from '@/lib/measure'
import { useStatsStore } from '@/stores/stats'

const OPTIONS = [
  { value: 'plays', label: 'Plays' },
  { value: 'time', label: 'Time' },
]

const stats = useStatsStore()

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const measure = measureSchema.safeParse(value)
  if (measure.success)
    void stats.setMeasure(measure.data)
}
</script>

<template>
  <div class="flex items-center gap-2 text-sm">
    <span id="measure-label" class="text-muted-foreground">Bars show</span>
    <ToggleGroup
      type="single"
      size="sm"
      class="gap-0 rounded-md border border-input"
      aria-labelledby="measure-label"
      :model-value="stats.measure"
      @update:model-value="onSelected"
    >
      <ToggleGroupItem v-for="option in OPTIONS" :key="option.value" :value="option.value">
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
  </div>
</template>
