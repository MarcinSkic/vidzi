<script setup lang="ts">
import type { AnilistEntry } from '@/types/discord'
import { computed, shallowRef } from 'vue'

const props = defineProps<{
  entry: AnilistEntry
}>()

// The object, not the address: every fetch brings a new object, and then the same address is tried again.
const failedEntry = shallowRef<AnilistEntry | null>(null)

const isShown = computed(() => props.entry.coverUrl !== null && props.entry !== failedEntry.value)
</script>

<template>
  <!-- `lazy`: nothing is downloaded while the tab is hidden. No `alt` text, the title is next to it. -->
  <img
    v-if="isShown"
    :src="entry.coverUrl ?? undefined"
    alt=""
    loading="lazy"
    referrerpolicy="no-referrer"
    class="shrink-0 rounded-sm bg-muted object-cover"
    @error="failedEntry = entry"
  >
</template>
