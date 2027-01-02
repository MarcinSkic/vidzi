<script setup lang="ts">
import type { ScrobbleModel } from '@/types/scrobbles'
import { computed } from 'vue'
import { toast } from 'vue-sonner'
import { ContextMenuItem, ContextMenuSeparator } from '@/components/ui/context-menu'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import EditMenuItems from './EditMenuItems.vue'
import { addableFolders } from './scrobbleAnilist'
import { useScrobbleAnilist } from './useScrobbleAnilist'

// The items only; `DataTable` shows the menu around them.
const props = defineProps<{
  scrobble: ScrobbleModel
}>()

const emit = defineEmits<{
  editAnilist: [path: string]
  addFolder: [folders: string[]]
  edit: []
  delete: []
}>()

const discord = useDiscordStore()

const { obstacle, discordFile } = useScrobbleAnilist(() => props.scrobble)
const folders = computed(() => addableFolders(props.scrobble, discord.config))

function editAnilist(): void {
  if (props.scrobble.location !== null)
    emit('editAnilist', props.scrobble.location)
}

async function removeAnilist(path: string): Promise<void> {
  try {
    await discord.removeFile(path)
  }
  catch (error) {
    // Without the message, which could quote the user's file: that must not get into the log.
    logError('Removing the AniList entry of a file failed')
    toast.error(`Could not remove the AniList entry: ${errorMessage(error)}`)
  }
}
</script>

<template>
  <EditMenuItems @edit="emit('edit')" @delete="emit('delete')" />
  <ContextMenuSeparator />
  <!-- Grey instead of half transparent when disabled: the reason has to be readable. -->
  <ContextMenuItem
    :disabled="obstacle !== null"
    class="flex-col items-start data-[disabled]:text-muted-foreground data-[disabled]:opacity-100"
    @select="editAnilist"
  >
    {{ discordFile === null ? 'Add AniList entry…' : 'Edit AniList entry…' }}
    <span v-if="obstacle !== null" class="text-xs">{{ obstacle }}</span>
  </ContextMenuItem>
  <ContextMenuItem v-if="folders.length > 0" @select="emit('addFolder', folders)">
    Add folder to Discord list…
  </ContextMenuItem>
  <ContextMenuItem v-if="discordFile !== null" @select="removeAnilist(discordFile.path)">
    Remove AniList entry
  </ContextMenuItem>
</template>
