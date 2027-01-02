<script setup lang="ts">
import { Link2, Link2Off } from '@lucide/vue'
import { Button } from '@/components/ui/button'

// The chain between two fields, as next to the width and height in graphics editors.
defineProps<{
  disabled: boolean
}>()

const isLinked = defineModel<boolean>({ required: true })
</script>

<template>
  <div class="flex flex-col items-center">
    <!-- The bracket that joins the button with both fields. -->
    <div aria-hidden="true" class="mr-4 w-3 flex-1 rounded-tr-md border-t border-r" :class="{ 'border-dashed': !isLinked }" />
    <Button
      type="button"
      variant="ghost"
      size="icon-sm"
      :disabled="disabled"
      :aria-pressed="isLinked"
      aria-label="Change the name and the path together"
      :title="isLinked
        ? 'The name and the path change together. Click to change them separately.'
        : 'The name and the path change separately. Click to change them together.'"
      @click="isLinked = !isLinked"
    >
      <Link2 v-if="isLinked" />
      <Link2Off v-else class="text-muted-foreground" />
    </Button>
    <div aria-hidden="true" class="mr-4 w-3 flex-1 rounded-br-md border-r border-b" :class="{ 'border-dashed': !isLinked }" />
  </div>
</template>
