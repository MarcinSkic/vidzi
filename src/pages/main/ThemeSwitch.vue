<script setup lang="ts">
import { Monitor, Moon, Sun } from '@lucide/vue'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { themeChoiceSchema, useThemeStore } from '@/stores/theme'

const OPTIONS = [
  { value: 'system', label: 'System theme', icon: Monitor },
  { value: 'light', label: 'Light theme', icon: Sun },
  { value: 'dark', label: 'Dark theme', icon: Moon },
]

const theme = useThemeStore()

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const choice = themeChoiceSchema.safeParse(value)
  if (choice.success)
    theme.choose(choice.data)
}
</script>

<template>
  <ToggleGroup
    type="single"
    size="sm"
    class="gap-0 rounded-md border border-input"
    aria-label="Theme"
    :model-value="theme.choice"
    @update:model-value="onSelected"
  >
    <ToggleGroupItem
      v-for="option in OPTIONS"
      :key="option.value"
      :value="option.value"
      :aria-label="option.label"
      :title="option.label"
    >
      <component :is="option.icon" />
    </ToggleGroupItem>
  </ToggleGroup>
</template>
