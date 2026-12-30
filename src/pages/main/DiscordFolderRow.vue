<script setup lang="ts">
import type { DiscordFolder, ShownText } from '@/types/discord'
import { Trash2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { shownTextSchema } from '@/types/discord'

defineProps<{
  folder: DiscordFolder
}>()

const emit = defineEmits<{
  selectText: [shownText: ShownText]
  remove: []
}>()

const OPTIONS: { value: ShownText, label: string }[] = [
  { value: 'fileName', label: 'File name' },
  { value: 'title', label: 'Title' },
]

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const shownText = shownTextSchema.safeParse(value)
  if (shownText.success)
    emit('selectText', shownText.data)
}
</script>

<template>
  <li class="flex items-center gap-3 px-3 py-2">
    <!-- Wrapped, not cut: the end of a path says the most. -->
    <span class="min-w-0 flex-1 text-sm wrap-anywhere">{{ folder.path }}</span>
    <ToggleGroup
      type="single"
      size="sm"
      class="shrink-0 gap-0 rounded-md border border-input"
      :aria-label="`Shown for files in ${folder.path}`"
      :model-value="folder.shownText"
      @update:model-value="onSelected"
    >
      <!-- The background of the selected one is pale, so the other one is dimmed too. -->
      <ToggleGroupItem
        v-for="option in OPTIONS"
        :key="option.value"
        :value="option.value"
        class="data-[state=off]:font-normal data-[state=off]:text-muted-foreground"
      >
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
    <Button
      variant="outline"
      size="icon-sm"
      class="shrink-0"
      :aria-label="`Remove ${folder.path}`"
      title="Remove"
      @click="emit('remove')"
    >
      <Trash2 />
    </Button>
  </li>
</template>
