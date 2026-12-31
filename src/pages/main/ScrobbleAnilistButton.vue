<script setup lang="ts">
import type { ScrobbleModel } from '@/types/scrobbles'
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
import { useScrobbleAnilist } from './useScrobbleAnilist'

const props = defineProps<{
  scrobble: ScrobbleModel
}>()

const emit = defineEmits<{
  /** With the button itself, so that the focus can come back to it. */
  editAnilist: [path: string, opener: HTMLElement]
}>()

const { obstacle, discordFile } = useScrobbleAnilist(() => props.scrobble)

const label = computed(() => discordFile.value === null
  ? 'Add AniList entry'
  : 'Edit AniList entry')

function editAnilist(event: MouseEvent): void {
  if (obstacle.value === null && props.scrobble.location !== null)
    emit('editAnilist', props.scrobble.location, event.currentTarget as HTMLElement)
}
</script>

<template>
  <!-- `aria-disabled`, not `disabled`: a disabled button gets neither the mouse nor the focus, so
       nobody could read the reason. `h-6` is the height of the title line. -->
  <Button
    variant="outline"
    class="h-6 shrink-0 px-2 text-xs aria-disabled:cursor-not-allowed aria-disabled:text-muted-foreground aria-disabled:hover:bg-background"
    :aria-label="`${label} for this file`"
    :aria-disabled="obstacle !== null"
    :title="obstacle ?? undefined"
    @click="editAnilist"
  >
    {{ label }}
  </Button>
</template>
