<script setup lang="ts">
import type { DiscordFolder, FolderForm } from '@/types/discord'
import { computed, ref, shallowRef, useId, useTemplateRef } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { useDiscordStore } from '@/stores/discord'
import DiscordFolderForm from './DiscordFolderForm.vue'
import { FOLDER_PRESETS } from './folderPresets'

const emit = defineEmits<{
  /** The parent knows what opened the dialog, and whether it is still there. */
  returnFocus: []
}>()

defineExpose({ open })

const discord = useDiscordStore()
const id = useId()
const form = useTemplateRef('form')

const isOpen = ref(false)
const isSaving = ref(false)
/** Kept from the opening: the player can go on to a file somewhere else. From the nearest one. */
const folders = shallowRef<string[]>([])
const path = ref('')
/** A new form every time, also when the last one is still disappearing. */
const formKey = ref(0)

/** As Rust would add it. Not on the list until it is saved. */
const folder = computed<DiscordFolder>(() => ({
  path: path.value,
  anilist: null,
  nameRegex: discord.config?.defaultNameRegex ?? '',
  line1: FOLDER_PRESETS[0]?.line1 ?? '',
  line2: '',
  thumbnailSource: null,
}))

function open(choices: string[]): void {
  const nearest = choices[0]
  if (nearest === undefined)
    return
  folders.value = choices
  path.value = nearest
  formKey.value++
  isOpen.value = true
}

/** Escape, a click outside and the cross. */
function onOpenChange(shouldBeOpen: boolean): void {
  // As with "Cancel": the error of the save would have nowhere to be shown.
  if (!isSaving.value)
    isOpen.value = shouldBeOpen
}

async function save(newForm: FolderForm): Promise<void> {
  isSaving.value = true
  try {
    await discord.addFolder(path.value, newForm)
  }
  finally {
    isSaving.value = false
  }
}
</script>

<template>
  <Dialog :open="isOpen" @update:open="onOpenChange">
    <DialogContent
      v-if="folders.length > 0"
      class="max-h-[calc(100dvh-2rem)] max-w-2xl grid-cols-[minmax(0,1fr)] overflow-y-auto"
      @open-auto-focus.prevent="form?.focusFirstField()"
      @close-auto-focus.prevent="emit('returnFocus')"
    >
      <DialogHeader>
        <DialogTitle>Add a folder to Discord</DialogTitle>
        <DialogDescription>
          Files from this folder and its subfolders will be shown on Discord. Nothing is added until you
          press Save.
        </DialogDescription>
      </DialogHeader>
      <p v-if="folders.length === 1" class="text-sm font-medium wrap-anywhere">
        {{ path }}
      </p>
      <fieldset v-else class="flex flex-col gap-1.5" :disabled="isSaving">
        <legend class="mb-1.5 text-sm font-medium">
          Folder
        </legend>
        <label v-for="choice in folders" :key="choice" class="flex items-start gap-2 text-sm">
          <input v-model="path" type="radio" :name="`${id}-folder`" :value="choice" class="mt-0.5 size-4 shrink-0 accent-primary">
          <span class="min-w-0 wrap-anywhere">{{ choice }}</span>
        </label>
      </fieldset>
      <DiscordFolderForm
        :key="formKey"
        ref="form"
        :folder="folder"
        :save="save"
        @close="isOpen = false"
      />
    </DialogContent>
  </Dialog>
</template>
