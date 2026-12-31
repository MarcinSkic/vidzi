<script setup lang="ts">
import type { DiscordFolder, ShownText } from '@/types/discord'
import { Pencil, Trash2 } from '@lucide/vue'
import { computed, nextTick, ref, useId } from 'vue'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { isFileInFolder } from '@/lib/paths'
import { useDiscordStore } from '@/stores/discord'
import { shownTextSchema } from '@/types/discord'
import CoverImage from './CoverImage.vue'
import DiscordAnilistForm from './DiscordAnilistForm.vue'

const props = defineProps<{
  folder: DiscordFolder
}>()

const emit = defineEmits<{
  selectText: [shownText: ShownText]
  remove: []
}>()

const OPTIONS: { value: ShownText, label: string }[] = [
  { value: 'fileName', label: 'File name' },
  { value: 'title', label: 'Title' },
  { value: 'anilist', label: 'AniList' },
  { value: 'perFile', label: 'Per file' },
]

const discord = useDiscordStore()
const id = useId()
const isFormOpen = ref(false)
/** The form may have fetched a cover that could not be downloaded here before. */
const closedForms = ref(0)

const filesText = computed(() => {
  const count = discord.config?.files.filter(file => isFileInFolder(file.path, props.folder.path)).length ?? 0
  if (count === 0)
    return 'No files have an AniList entry yet.'
  return count === 1
    ? '1 file has its own AniList entry.'
    : `${count} files have their own AniList entry.`
})

function onSelected(value: unknown): void {
  // A click on the selected one unselects it and gives no value; one must stay selected.
  const shownText = shownTextSchema.safeParse(value)
  if (!shownText.success)
    return
  // Without an entry there is nothing to switch to yet: saving the form does it.
  if (shownText.data === 'anilist' && props.folder.anilist === null)
    isFormOpen.value = true
  else
    emit('selectText', shownText.data)
}

async function closeForm(): Promise<void> {
  isFormOpen.value = false
  closedForms.value++
  await nextTick()
  // "Edit" is not there when the form was opened with the option "AniList".
  const opener = document.getElementById(`${id}-edit`) ?? document.getElementById(`${id}-anilist`)
  opener?.focus()
}
</script>

<template>
  <li class="flex flex-col gap-2 px-3 py-2">
    <div class="flex flex-wrap items-center justify-end gap-x-3 gap-y-2">
      <!-- Wrapped, not cut: the end of a path says the most. With too little room for it, the rest goes below. -->
      <span class="min-w-48 flex-1 text-sm wrap-anywhere">{{ folder.path }}</span>
      <ToggleGroup
        type="single"
        size="sm"
        class="shrink-0 gap-0 rounded-md border border-input"
        :aria-label="`Shown for files in ${folder.path}`"
        :model-value="folder.shownText"
        @update:model-value="onSelected"
      >
        <!-- The background of the selected one is pale, so the other ones are dimmed too. -->
        <ToggleGroupItem
          v-for="option in OPTIONS"
          :id="`${id}-${option.value}`"
          :key="option.value"
          :value="option.value"
          class="data-[state=off]:font-normal data-[state=off]:text-muted-foreground"
        >
          {{ option.label }}
        </ToggleGroupItem>
      </ToggleGroup>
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
    <div v-if="folder.shownText === 'anilist' && folder.anilist !== null" class="flex items-center gap-3">
      <CoverImage :key="closedForms" :cover-url="folder.anilist.coverUrl" class="h-12 w-8.5" />
      <span class="min-w-0 flex-1 text-sm font-medium wrap-anywhere">{{ folder.anilist.title }}</span>
      <Button
        :id="`${id}-edit`"
        variant="outline"
        size="sm"
        class="shrink-0"
        :disabled="isFormOpen"
        :aria-expanded="isFormOpen"
        :aria-label="`Edit AniList for ${folder.path}`"
        @click="isFormOpen = true"
      >
        <Pencil />
        Edit
      </Button>
    </div>
    <p v-if="folder.shownText === 'perFile'" class="text-sm text-muted-foreground">
      {{ filesText }} Files without one show nothing. To set one, right-click a scrobble in History.
    </p>
    <DiscordAnilistForm v-if="isFormOpen" :folder="folder" @close="closeForm" />
  </li>
</template>
