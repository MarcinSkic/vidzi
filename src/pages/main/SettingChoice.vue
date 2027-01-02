<script setup lang="ts" generic="K extends 'thumbnailSource' | 'logLevel'">
import type { Settings } from '@/types/settings'
import { useId } from 'vue'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useSaveSetting } from './useSaveSetting'

const props = defineProps<{
  setting: K
  /** The saved one, shown also after a failed save. */
  value: Settings[K]
  label: string
  options: { value: Settings[K], label: string }[]
}>()

const slots = defineSlots<{
  help?: () => unknown
}>()

const save = useSaveSetting()
const id = useId()

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const option = props.options.find(option => option.value === value)
  if (option !== undefined)
    void save(props.setting, option.value)
}
</script>

<template>
  <div class="flex flex-col items-start gap-1.5">
    <span :id="`${id}-label`" class="text-sm font-medium">{{ label }}</span>
    <ToggleGroup
      type="single"
      size="sm"
      class="flex-wrap justify-start gap-0 rounded-md border border-input"
      :aria-labelledby="`${id}-label`"
      :aria-describedby="slots.help && `${id}-help`"
      :model-value="value"
      @update:model-value="onSelected"
    >
      <ToggleGroupItem v-for="option in options" :key="option.value" :value="option.value">
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
    <p v-if="slots.help" :id="`${id}-help`" class="text-sm text-muted-foreground">
      <slot name="help" />
    </p>
  </div>
</template>
