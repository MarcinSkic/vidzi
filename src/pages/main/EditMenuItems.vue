<script setup lang="ts">
import { ContextMenuItem } from '@/components/ui/context-menu'

// In the menus of both tables, History and Files.
const emit = defineEmits<{
  edit: []
  delete: []
}>()
</script>

<template>
  <ContextMenuItem @select="emit('edit')">
    Edit…
  </ContextMenuItem>
  <ContextMenuItem @select="emit('delete')">
    Delete…
  </ContextMenuItem>
</template>
