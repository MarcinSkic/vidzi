<script setup lang="ts">
import { computed } from 'vue'
import { splitLastName } from '@/lib/paths'

const props = defineProps<{
  path: string
}>()

const parts = computed(() => splitLastName(props.path))
</script>

<template>
  <!-- When there is too little room, the path is cut before the name of the folder itself. -->
  <div class="flex" :title="path">
    <span class="truncate text-muted-foreground">{{ parts.parent }}</span>
    <span class="max-w-full shrink-0 truncate">{{ parts.name }}</span>
  </div>
</template>
