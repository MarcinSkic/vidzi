<script setup lang="ts">
import type { ScrobbleModel } from '@/types/scrobbles'
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
import { useDiscordStore } from '@/stores/discord'
import { addableFolders } from './scrobbleAnilist'

const props = defineProps<{
  scrobble: ScrobbleModel
}>()

const emit = defineEmits<{
  /** With the button itself, so that the focus can come back to it. */
  addFolder: [folders: string[], opener: HTMLElement]
}>()

const discord = useDiscordStore()
const folders = computed(() => addableFolders(props.scrobble, discord.config))
</script>

<template>
  <!-- `h-6` is the height of the title line. -->
  <Button
    v-if="folders.length > 0"
    variant="outline"
    class="h-6 shrink-0 px-2 text-xs"
    aria-label="Add the folder of this file to Discord"
    title="Show files from this folder on Discord"
    @click="emit('addFolder', folders, $event.currentTarget as HTMLElement)"
  >
    Add folder
  </Button>
</template>
