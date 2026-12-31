<script setup lang="ts">
import { computed, ref } from 'vue'

const props = defineProps<{
  coverUrl: string | null
}>()

// The address, not just "failed": another cover is tried again, but the same one is not, although the
// status brings it every second. For a new attempt the parent gives the component a new `key`.
const failedUrl = ref<string | null>(null)

const isShown = computed(() => props.coverUrl !== null && props.coverUrl !== failedUrl.value)
</script>

<template>
  <!-- Nothing at all without a cover, so size and border come from the parent and disappear with it.
       `lazy`: nothing is downloaded while the tab is hidden. No `alt` text, the title is next to it. -->
  <img
    v-if="isShown"
    :src="coverUrl ?? undefined"
    alt=""
    loading="lazy"
    referrerpolicy="no-referrer"
    class="shrink-0 rounded-sm bg-muted object-cover"
    @error="failedUrl = coverUrl"
  >
</template>
