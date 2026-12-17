<script setup lang="ts">
import type { DateValue } from '@internationalized/date'
import { CalendarIcon, X } from '@lucide/vue'
import { ref } from 'vue'
import { Button } from '@/components/ui/button'
import { Calendar } from '@/components/ui/calendar'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'

// shadcn-vue Date Picker (Popover + Calendar) with a clear button; the day is shown as ISO
// `YYYY-MM-DD`, like the dates in the tables.
defineProps<{
  placeholder: string
  minValue?: DateValue
  maxValue?: DateValue
}>()

const day = defineModel<DateValue | undefined>({ required: true })

const isOpen = ref(false)

function select(value: DateValue | DateValue[] | undefined): void {
  // The calendar is in single-date mode, so it never emits an array.
  if (Array.isArray(value))
    return
  day.value = value
  isOpen.value = false
}
</script>

<template>
  <div class="flex items-center gap-1">
    <Popover v-model:open="isOpen">
      <PopoverTrigger as-child>
        <Button variant="outline" class="w-40 justify-start font-normal" :class="{ 'text-muted-foreground': !day }">
          <CalendarIcon />
          {{ day ? day.toString() : placeholder }}
        </Button>
      </PopoverTrigger>
      <PopoverContent class="w-auto p-0">
        <Calendar
          :model-value="day"
          :min-value="minValue"
          :max-value="maxValue"
          :week-starts-on="1"
          initial-focus
          @update:model-value="select"
        />
      </PopoverContent>
    </Popover>
    <Button v-if="day" variant="ghost" size="icon-sm" aria-label="Clear date" @click="day = undefined">
      <X />
    </Button>
  </div>
</template>
