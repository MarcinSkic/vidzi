<script setup lang="ts">
import type { DateValue } from '@internationalized/date'
import { ref } from 'vue'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { toFilters } from '@/lib/filters'
import { useStatsStore } from '@/stores/stats'
import DateField from './DateField.vue'

const stats = useStatsStore()

const fileNameRegex = ref('')
const fromDay = ref<DateValue | undefined>()
const toDay = ref<DateValue | undefined>()
const excludeImported = ref(false)

function apply(): void {
  void stats.applyFilters(toFilters({
    fileNameRegex: fileNameRegex.value,
    fromDay: fromDay.value,
    toDay: toDay.value,
    excludeImported: excludeImported.value,
  }))
}

function reset(): void {
  fileNameRegex.value = ''
  fromDay.value = undefined
  toDay.value = undefined
  excludeImported.value = false
  apply()
}
</script>

<template>
  <form class="flex flex-wrap items-end gap-4" @submit.prevent="apply">
    <div class="flex min-w-56 flex-1 flex-col gap-1.5">
      <Label for="file-name-regex">File name (regex)</Label>
      <Input
        id="file-name-regex"
        :model-value="fileNameRegex"
        placeholder="e.g. (?i)one piece"
        spellcheck="false"
        @update:model-value="value => fileNameRegex = String(value)"
      />
    </div>
    <div class="flex flex-col gap-1.5">
      <Label>From</Label>
      <DateField v-model="fromDay" placeholder="Any day" :max-value="toDay" />
    </div>
    <div class="flex flex-col gap-1.5">
      <Label>To</Label>
      <DateField v-model="toDay" placeholder="Any day" :min-value="fromDay" />
    </div>
    <div class="flex h-10 items-center gap-2">
      <Checkbox id="exclude-imported" v-model="excludeImported" />
      <Label for="exclude-imported">Exclude imported</Label>
    </div>
    <div class="flex gap-2">
      <Button type="submit">
        Apply
      </Button>
      <Button type="button" variant="outline" @click="reset">
        Reset
      </Button>
    </div>
  </form>
</template>
