<script setup lang="ts">
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useStatsStore } from '@/stores/stats'
import DateField from './DateField.vue'
import { useFiltersForm } from './useFiltersForm'

const stats = useStatsStore()

const {
  fileRegex,
  fromDay,
  toDay,
  excludeImported,
  applyNow,
  applyAfterTyping,
  setDays,
  setFileName,
  reset,
} = useFiltersForm(stats.applyFilters)

// For the chart, which moves the range of days, and for the names in Files.
defineExpose({ setDays, setFileName })

function onRegexTyped(value: string | number): void {
  fileRegex.value = String(value)
  applyAfterTyping()
}
</script>

<template>
  <!-- `@update:model-value` comes after `v-model`, so the new value is set before it is applied. -->
  <form class="flex flex-wrap items-start gap-4" @submit.prevent="applyNow">
    <div class="flex min-w-56 flex-1 flex-col gap-1.5">
      <Label for="file-regex">Path or file name (regex)</Label>
      <Input
        id="file-regex"
        :model-value="fileRegex"
        placeholder="e.g. (?i)anime.*one piece"
        spellcheck="false"
        :aria-invalid="stats.fileRegexError !== null"
        :aria-describedby="stats.fileRegexError !== null ? 'file-regex-error' : undefined"
        @update:model-value="onRegexTyped"
      />
      <!-- Monospaced and with its line breaks: the message points at the place with a `^`. -->
      <p
        v-if="stats.fileRegexError !== null"
        id="file-regex-error"
        class="font-mono text-xs break-words whitespace-pre-wrap text-destructive"
      >
        {{ stats.fileRegexError }}
      </p>
    </div>
    <div class="flex flex-col gap-1.5">
      <Label>From</Label>
      <DateField v-model="fromDay" placeholder="Any day" :max-value="toDay" @update:model-value="applyNow" />
    </div>
    <div class="flex flex-col gap-1.5">
      <Label>To</Label>
      <DateField v-model="toDay" placeholder="Any day" :min-value="fromDay" @update:model-value="applyNow" />
    </div>
    <!-- `mt-5`: level with the fields, which have a label above. -->
    <div class="mt-5 flex h-10 items-center gap-2">
      <Checkbox id="exclude-imported" v-model="excludeImported" @update:model-value="applyNow" />
      <Label for="exclude-imported">Exclude imported</Label>
    </div>
    <Button type="button" variant="outline" class="mt-5" @click="reset">
      Reset
    </Button>
  </form>
</template>
