<script setup lang="ts">
import type { AnilistEntry } from '@/types/discord'
import { ref, shallowRef, useTemplateRef } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { fileNameOf } from '@/lib/paths'
import { useDiscordStore } from '@/stores/discord'
import AnilistForm from './AnilistForm.vue'
import { findDiscordFile } from './scrobbleAnilist'

const emit = defineEmits<{
  /** The parent knows what opened the dialog, and whether it is still there. */
  returnFocus: []
}>()

defineExpose({ open })

const discord = useDiscordStore()
const form = useTemplateRef('form')

const isOpen = ref(false)
const isSaving = ref(false)
/**
 * What was chosen, not the row of the table: the row can change or disappear while the dialog is open,
 * and the player can go on to the next file. It stays after closing, for the closing animation.
 */
const edited = shallowRef<{ path: string, entry: AnilistEntry | null } | null>(null)
/** A new form every time, also when the last one is still disappearing. */
const formKey = ref(0)

function open(path: string): void {
  edited.value = {
    path,
    entry: findDiscordFile(path, discord.config)?.anilist ?? null,
  }
  formKey.value++
  isOpen.value = true
}

/** Escape, a click outside and the cross. */
function onOpenChange(shouldBeOpen: boolean): void {
  // As with "Cancel": the error of the save would have nowhere to be shown.
  if (!isSaving.value)
    isOpen.value = shouldBeOpen
}

async function save(path: string, entry: AnilistEntry): Promise<void> {
  isSaving.value = true
  try {
    await discord.setFileAnilist(path, entry)
  }
  finally {
    isSaving.value = false
  }
}
</script>

<template>
  <Dialog :open="isOpen" @update:open="onOpenChange">
    <DialogContent
      v-if="edited !== null"
      class="max-h-[calc(100dvh-2rem)] grid-cols-[minmax(0,1fr)] overflow-y-auto"
      @open-auto-focus.prevent="form?.focusFirstField()"
      @close-auto-focus.prevent="emit('returnFocus')"
    >
      <DialogHeader>
        <DialogTitle>AniList entry of a file</DialogTitle>
        <DialogDescription class="wrap-anywhere">
          {{ fileNameOf(edited.path) }}
        </DialogDescription>
      </DialogHeader>
      <AnilistForm
        :key="formKey"
        ref="form"
        :path="edited.path"
        :initial-entry="edited.entry"
        :save="entry => save(edited!.path, entry)"
        @close="isOpen = false"
      />
    </DialogContent>
  </Dialog>
</template>
