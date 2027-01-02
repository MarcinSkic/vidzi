<script setup lang="ts" generic="K extends keyof Settings">
import type { Settings } from '@/types/settings'
import { computed, useId, useTemplateRef } from 'vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useSaveSetting } from './useSaveSetting'
import { useSettingField } from './useSettingField'

// The rest of the attributes (width, `inputmode`, …) goes to the input.
defineOptions({ inheritAttrs: false })

const props = defineProps<{
  setting: K
  /** The saved one. */
  value: Settings[K]
  label: string
  /** Shown after the field. */
  unit?: string
  format: (value: Settings[K]) => string
  /** `undefined` = the text cannot be used. */
  parse: (text: string) => Settings[K] | undefined
  /** What to type instead of a text that cannot be used. */
  invalidText?: string
}>()

const slots = defineSlots<{
  /** Buttons beside the field. */
  default?: () => unknown
  help?: () => unknown
}>()

const save = useSaveSetting()
const {
  text,
  isInvalid,
  saveError,
  commit,
  retry,
  enter,
} = useSettingField<Settings[K]>({
  saved: () => props.value,
  format: value => props.format(value),
  parse: typed => props.parse(typed),
  save: value => save(props.setting, value),
})

defineExpose({ enter, focus })

const id = useId()
const row = useTemplateRef<HTMLDivElement>('row')

const error = computed(() => {
  if (isInvalid.value)
    return props.invalidText ?? 'This cannot be used.'
  return saveError.value === null
    ? null
    : `Not saved: ${saveError.value}`
})

const description = computed(() => [
  props.unit !== undefined && `${id}-unit`,
  error.value !== null && `${id}-error`,
  slots.help !== undefined && `${id}-help`,
].filter(Boolean).join(' '))

function focus(): void {
  row.value?.querySelector('input')?.focus()
}
</script>

<template>
  <div class="flex flex-col gap-1.5">
    <Label :for="id">{{ label }}</Label>
    <div ref="row" class="flex flex-wrap items-center gap-2">
      <Input
        :id="id"
        class="h-9"
        autocomplete="off"
        spellcheck="false"
        v-bind="$attrs"
        :model-value="text"
        :aria-invalid="error !== null"
        :aria-describedby="description"
        @update:model-value="text = String($event)"
        @change="commit"
        @keydown.enter="retry"
      />
      <span v-if="unit !== undefined" :id="`${id}-unit`" class="text-sm">{{ unit }}</span>
      <slot />
    </div>
    <p v-if="error !== null" :id="`${id}-error`" class="text-sm wrap-anywhere text-destructive">
      {{ error }}
    </p>
    <p v-if="slots.help" :id="`${id}-help`" class="text-sm wrap-anywhere text-muted-foreground">
      <slot name="help" />
    </p>
  </div>
</template>
