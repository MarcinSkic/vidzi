<script setup lang="ts">
import LabeledSwitch from './LabeledSwitch.vue'
import { useSaveSetting } from './useSaveSetting'

defineProps<{
  setting: 'trackVlc' | 'trackMpv' | 'saveDate'
  /** The saved one, shown also after a failed save. */
  value: boolean
  label: string
  /** The id of a help text. */
  describedBy?: string
}>()

const save = useSaveSetting()
</script>

<template>
  <LabeledSwitch
    :label="label"
    :described-by="describedBy"
    :model-value="value"
    @update:model-value="isOn => save(setting, isOn)"
  />
</template>
