<script setup lang="ts">
import { ArrowDown, ArrowUp, ArrowUpDown } from '@lucide/vue'
import { Button } from '@/components/ui/button'

defineProps<{
  label: string
  /** TanStack's `column.getIsSorted()`. */
  sorted: false | 'asc' | 'desc'
}>()

defineEmits<{
  toggle: []
}>()
</script>

<template>
  <Button variant="ghost" size="sm" class="-ml-3" @click="$emit('toggle')">
    {{ label }}
    <ArrowUp v-if="sorted === 'asc'" />
    <ArrowDown v-else-if="sorted === 'desc'" />
    <ArrowUpDown v-else class="opacity-40" />
  </Button>
</template>
