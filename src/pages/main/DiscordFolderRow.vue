<script setup lang="ts">
import type { DiscordFolder } from '@/types/discord'
import { Pencil, Trash2 } from '@lucide/vue'
import { computed, nextTick, ref, useId } from 'vue'
import { Button } from '@/components/ui/button'
import { isFileInFolder } from '@/lib/paths'
import { useDiscordStore } from '@/stores/discord'
import CoverImage from './CoverImage.vue'
import DiscordFolderForm from './DiscordFolderForm.vue'

const props = defineProps<{
  folder: DiscordFolder
}>()

const emit = defineEmits<{
  remove: []
}>()

const discord = useDiscordStore()
const id = useId()
const isFormOpen = ref(false)
/** The form may have fetched a cover that could not be downloaded here before. */
const closedForms = ref(0)

/** `null` when there is nothing to say. */
const ownEntriesText = computed(() => {
  const count = discord.config?.files.filter(file => isFileInFolder(file.path, props.folder.path)).length ?? 0
  if (count === 0)
    return null
  return count === 1
    ? '1 file has its own AniList entry.'
    : `${count} files have their own AniList entry.`
})

async function closeForm(): Promise<void> {
  isFormOpen.value = false
  closedForms.value++
  await nextTick()
  document.getElementById(`${id}-edit`)?.focus()
}
</script>

<template>
  <li class="flex flex-col gap-2 px-3 py-2">
    <div class="flex flex-wrap items-center justify-end gap-x-3 gap-y-2">
      <!-- Wrapped, not cut: the end of a path says the most. With too little room for it, the rest goes below. -->
      <span class="min-w-48 flex-1 text-sm wrap-anywhere">{{ folder.path }}</span>
      <Button
        :id="`${id}-edit`"
        variant="outline"
        size="sm"
        class="shrink-0"
        :disabled="isFormOpen"
        :aria-expanded="isFormOpen"
        :aria-label="`Edit ${folder.path}`"
        @click="isFormOpen = true"
      >
        <Pencil />
        Edit
      </Button>
      <Button
        variant="outline"
        size="icon-sm"
        class="shrink-0"
        :aria-label="`Remove ${folder.path}`"
        title="Remove"
        @click="emit('remove')"
      >
        <Trash2 />
      </Button>
    </div>
    <div v-if="folder.anilist !== null" class="flex items-center gap-3">
      <CoverImage :key="closedForms" :cover-url="folder.anilist.coverUrl" class="h-12 w-8.5" />
      <span class="min-w-0 flex-1 text-sm font-medium wrap-anywhere">{{ folder.anilist.title }}</span>
    </div>
    <div class="flex flex-col gap-0.5 font-mono text-xs wrap-anywhere text-muted-foreground">
      <p>
        <span class="sr-only">First line: </span>{{ folder.line1 }}
      </p>
      <p v-if="folder.line2 !== ''">
        <span class="sr-only">Second line: </span>{{ folder.line2 }}
      </p>
    </div>
    <p v-if="ownEntriesText !== null" class="text-sm text-muted-foreground">
      {{ ownEntriesText }}
    </p>
    <DiscordFolderForm
      v-if="isFormOpen"
      :folder="folder"
      :save="form => discord.setFolder(folder.path, form)"
      @close="closeForm"
    />
  </li>
</template>
