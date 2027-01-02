<script setup lang="ts">
import type { ThumbnailSource } from '@/types/settings'
import { useId } from 'vue'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'

defineProps<{
  disabled: boolean
}>()

/** `null` = as in the settings. */
const model = defineModel<ThumbnailSource | null>({ required: true })

// The group needs a text for every choice, so `null` has a name here.
const OPTIONS: { name: string, source: ThumbnailSource | null, label: string }[] = [
  { name: 'settings', source: null, label: 'Same as in Settings' },
  { name: 'cover', source: 'cover', label: 'AniList cover' },
  { name: 'file', source: 'file', label: 'File thumbnail' },
]

const id = useId()

function onSelected(name: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const option = OPTIONS.find(option => option.name === name)
  if (option !== undefined)
    model.value = option.source
}
</script>

<template>
  <div class="flex flex-col items-start gap-1.5">
    <span :id="`${id}-label`" class="text-sm font-medium">Pictures in the lists</span>
    <ToggleGroup
      type="single"
      size="sm"
      class="flex-wrap justify-start gap-0 rounded-md border border-input"
      :aria-labelledby="`${id}-label`"
      :aria-describedby="`${id}-help`"
      :disabled="disabled"
      :model-value="model ?? 'settings'"
      @update:model-value="onSelected"
    >
      <ToggleGroupItem v-for="option in OPTIONS" :key="option.name" :value="option.name">
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
    <p :id="`${id}-help`" class="text-xs text-muted-foreground">
      Only for History, Files and Folders in this window, not for Discord or the card at the top. When a
      file does not have the chosen picture, the other one is shown.
    </p>
  </div>
</template>
