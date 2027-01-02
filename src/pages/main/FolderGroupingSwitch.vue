<script setup lang="ts">
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useStatsStore } from '@/stores/stats'
import { folderGroupingSchema } from '@/types/query'

const OPTIONS = [
  { value: 'fullPath', label: 'Full path' },
  { value: 'name', label: 'Folder name' },
]

const stats = useStatsStore()

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const grouping = folderGroupingSchema.safeParse(value)
  if (grouping.success)
    void stats.setFolderGrouping(grouping.data)
}
</script>

<template>
  <div class="flex items-center gap-2 text-sm">
    <span id="folder-grouping-label" class="text-muted-foreground">Group by</span>
    <ToggleGroup
      type="single"
      size="sm"
      class="gap-0 rounded-md border border-input"
      aria-labelledby="folder-grouping-label"
      :model-value="stats.folderGrouping"
      @update:model-value="onSelected"
    >
      <ToggleGroupItem v-for="option in OPTIONS" :key="option.value" :value="option.value">
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
  </div>
</template>
