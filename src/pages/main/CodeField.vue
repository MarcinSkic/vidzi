<script setup lang="ts">
import { computed, useId, useTemplateRef } from 'vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

const props = defineProps<{
  label: string
  /** What is wrong with the text, shown below the field. */
  error: string | null
  readonly: boolean
  /** The id of a longer help text somewhere else in the form. */
  describedBy?: string
}>()

const slots = defineSlots<{
  /** A button beside the field. */
  default?: () => unknown
  help?: () => unknown
}>()

defineExpose({ focus })

const model = defineModel<string>({ required: true })

const id = useId()
const field = useTemplateRef<HTMLDivElement>('field')

const description = computed(() => [
  props.error !== null && `${id}-error`,
  slots.help !== undefined && `${id}-help`,
  props.describedBy,
].filter(Boolean).join(' '))

function focus(): void {
  field.value?.querySelector('input')?.focus()
}
</script>

<template>
  <div ref="field" class="flex flex-col gap-1.5">
    <Label :for="id">{{ label }}</Label>
    <div class="flex gap-2">
      <Input
        :id="id"
        class="min-w-0 flex-1 font-mono"
        :model-value="model"
        :readonly="readonly"
        spellcheck="false"
        autocomplete="off"
        :aria-invalid="error !== null"
        :aria-describedby="description"
        @update:model-value="model = String($event)"
      />
      <slot />
    </div>
    <!-- Monospaced and with its line breaks: the message about a pattern points at the place with a `^`. -->
    <p
      v-if="error !== null"
      :id="`${id}-error`"
      role="alert"
      class="font-mono text-xs wrap-anywhere whitespace-pre-wrap text-destructive"
    >
      {{ error }}
    </p>
    <p v-if="slots.help" :id="`${id}-help`" class="text-xs text-muted-foreground">
      <slot name="help" />
    </p>
  </div>
</template>
