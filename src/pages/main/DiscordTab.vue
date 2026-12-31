<script setup lang="ts">
import type { ShownText } from '@/types/discord'
import { FolderPlus } from '@lucide/vue'
import { computed, ref, useTemplateRef } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { errorMessage } from '@/lib/errors'
import { logError, pickFolders } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import DiscordFolderRow from './DiscordFolderRow.vue'

const discord = useDiscordStore()
const foldersHeading = useTemplateRef('foldersHeading')

const isAdding = ref(false)

const isTitleUsed = computed(() => discord.config?.folders.some(folder => folder.shownText === 'title') ?? false)

async function setEnabled(enabled: boolean): Promise<void> {
  try {
    await discord.setEnabled(enabled)
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`Saving the Discord switch failed: ${message}`)
    // Off works even when it could not be saved, and the message from Rust says so by itself.
    toast.error(enabled
      ? `Could not switch Discord on: ${message}`
      : message)
  }
}

async function addFolders(): Promise<void> {
  isAdding.value = true
  try {
    const paths = await pickFolders()
    if (paths !== null)
      await discord.addFolders(paths)
  }
  catch (error) {
    // Without the message, which quotes the user's folder: that must not get into the log.
    logError('Adding Discord folders failed')
    toast.error(`Could not add the folders: ${errorMessage(error)}`)
  }
  finally {
    isAdding.value = false
  }
}

async function setFolderText(path: string, shownText: ShownText): Promise<void> {
  try {
    await discord.setFolderText(path, shownText)
  }
  catch (error) {
    // Without the message, as above.
    logError('Changing the text of a Discord folder failed')
    toast.error(`Could not change the folder: ${errorMessage(error)}`)
  }
}

async function removeFolder(path: string): Promise<void> {
  try {
    await discord.removeFolder(path)
    // The clicked button disappears with its row, and the focus would be lost.
    foldersHeading.value?.focus({ preventScroll: true })
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`Removing a Discord folder failed: ${message}`)
    toast.error(`Could not remove the folder: ${message}`)
  }
}
</script>

<template>
  <div v-if="discord.config" class="flex max-w-3xl flex-col gap-6">
    <div class="flex flex-col gap-2">
      <div class="flex items-center gap-3">
        <!-- Green when on, hollow when off: the default colours look filled in both states. -->
        <Switch
          id="discord-enabled"
          class="data-[state=checked]:bg-green-600 data-[state=checked]:[&>span]:bg-white data-[state=unchecked]:border-muted-foreground data-[state=unchecked]:bg-transparent data-[state=unchecked]:[&>span]:bg-muted-foreground"
          aria-describedby="discord-explanation"
          :model-value="discord.config.enabled"
          @update:model-value="setEnabled"
        />
        <Label for="discord-enabled">Show on Discord</Label>
        <!-- Hidden from screen readers: the switch says it already. -->
        <span aria-hidden="true" class="text-sm text-muted-foreground">{{ discord.config.enabled ? 'On' : 'Off' }}</span>
      </div>
      <p id="discord-explanation" class="text-sm text-muted-foreground">
        While a file plays, your Discord profile shows its name, its title, or the anime from AniList
        that you choose for the folder, with its cover and the episode number. Only files from the
        folders below and their subfolders are shown. For a folder inside another, the setting of the
        inner one applies. An AniList entry set for a single file goes before the setting of its folder.
      </p>
    </div>

    <section aria-labelledby="discord-folders" class="flex flex-col gap-2">
      <div class="flex items-center justify-between gap-2">
        <h2
          id="discord-folders"
          ref="foldersHeading"
          tabindex="-1"
          class="rounded-sm font-semibold focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        >
          Folders
        </h2>
        <Button variant="outline" size="sm" :disabled="isAdding" @click="addFolders">
          <FolderPlus />
          Add folders
        </Button>
      </div>
      <ul v-if="discord.config.folders.length > 0" class="divide-y rounded-md border">
        <DiscordFolderRow
          v-for="folder in discord.config.folders"
          :key="folder.path"
          :folder="folder"
          @select-text="shownText => setFolderText(folder.path, shownText)"
          @remove="removeFolder(folder.path)"
        />
      </ul>
      <p v-else class="rounded-md border px-3 py-6 text-center text-sm text-muted-foreground">
        No folders yet. Nothing is shown on Discord until you add one.
      </p>
      <p v-if="isTitleUsed" class="text-sm text-muted-foreground">
        In folders set to Title, files without a title are not shown.
      </p>
    </section>
  </div>
  <Alert v-else-if="discord.loadError" variant="destructive">
    <AlertDescription>{{ discord.loadError }}</AlertDescription>
  </Alert>
  <p v-else class="py-6 text-center text-sm text-muted-foreground">
    Loading…
  </p>
</template>
