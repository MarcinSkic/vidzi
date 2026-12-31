<script setup lang="ts">
import type { AnilistEntry } from '@/types/discord'
import { LoaderCircle } from '@lucide/vue'
import { computed, nextTick, ref, useId, watch } from 'vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useDiscordStore } from '@/stores/discord'
import { isUsedElsewhere } from './anilistEntries'
import CoverImage from './CoverImage.vue'
import { useAnilistForm } from './useAnilistForm'

const props = defineProps<{
  /** The folder or the file that gets the entry. */
  path: string
  /** Read only once: later changes of it must not replace what the user types. */
  initialEntry: AnilistEntry | null
  save: (entry: AnilistEntry) => Promise<void>
  /** Given only when the entry is optional, which also adds the button that removes it. */
  saveWithoutEntry?: () => Promise<void>
}>()

const emit = defineEmits<{
  /** The entry as it would be saved now: after a fetch, a removal and an edit of the title. */
  entryChange: [entry: AnilistEntry | null]
  close: []
}>()

defineSlots<{
  /** More fields below the title, there once the form can be saved. */
  default?: (props: { isSaving: boolean }) => unknown
}>()

defineExpose({ focusFirstField })

const discord = useDiscordStore()
// Several forms can be open at once.
const id = useId()

const owners = computed(() => discord.config
  ? [
      ...discord.config.folders,
      ...discord.config.files,
    ]
  : [])

/** "Fetch" also tries a cover again that could not be downloaded. */
const fetchCount = ref(0)

const {
  link,
  entry,
  currentEntry,
  title,
  isFetching,
  fetchError,
  isSaving,
  saveError,
  isTitleTooShort,
  isLinkUnused,
  canSave,
  fetchFromAnilist,
  removeEntry,
  submit,
} = useAnilistForm({
  initialEntry: props.initialEntry,
  owners: () => owners.value,
  fetchEntry: discord.fetchEntry,
  save: newEntry => props.save(newEntry),
  saveWithoutEntry: props.saveWithoutEntry,
  onFetched: () => {
    fetchCount.value++
  },
  onSaved: () => emit('close'),
})

watch(currentEntry, newEntry => emit('entryChange', newEntry))

const isEntryOptional = computed(() => props.saveWithoutEntry !== undefined)

const isEntryShared = computed(() =>
  entry.value !== null && isUsedElsewhere(entry.value.id, props.path, owners.value))

const linkDescription = computed(() => [
  fetchError.value !== null && `${id}-link-error`,
  isLinkUnused.value && !isFetching.value && `${id}-link-unused`,
  `${id}-link-help`,
].filter(Boolean).join(' '))

/** Not done by the form itself when it appears: in a dialog that would be too early. */
function focusFirstField(): void {
  document.getElementById(entry.value === null
    ? `${id}-link`
    : `${id}-title`)?.focus()
}

async function removeAndFocusLink(): Promise<void> {
  removeEntry()
  await nextTick()
  // The clicked button has disappeared, and the focus would be lost.
  focusFirstField()
}

function cancel(): void {
  // The save cannot be taken back, and its error would have nowhere to be shown.
  if (!isSaving.value)
    emit('close')
}
</script>

<template>
  <div class="flex flex-col gap-4">
    <!-- Two forms, so that Enter fetches in the first field and saves in the others. -->
    <form class="flex flex-col gap-1.5" @submit.prevent="fetchFromAnilist">
      <Label :for="`${id}-link`">{{ isEntryOptional ? 'AniList link (optional)' : 'AniList link' }}</Label>
      <div class="flex gap-2">
        <Input
          :id="`${id}-link`"
          class="min-w-0 flex-1"
          :model-value="link"
          placeholder="https://anilist.co/anime/…"
          spellcheck="false"
          autocomplete="off"
          :aria-invalid="fetchError !== null"
          :aria-describedby="linkDescription"
          @update:model-value="link = String($event)"
        />
        <!-- Not disabled while fetching: a disabled button loses the focus. -->
        <Button type="submit" variant="outline">
          <LoaderCircle v-if="isFetching" class="animate-spin" />
          {{ isFetching ? 'Fetching…' : 'Fetch' }}
        </Button>
      </div>
      <p v-if="fetchError !== null" :id="`${id}-link-error`" role="alert" class="text-xs wrap-anywhere text-destructive">
        {{ fetchError }}
      </p>
      <p v-if="isLinkUnused && !isFetching" :id="`${id}-link-unused`" role="status" class="text-xs">
        {{ isEntryOptional && entry === null ? 'Press Fetch to use this link, or clear the field.' : 'Press Fetch to use this link.' }}
      </p>
      <p :id="`${id}-link-help`" class="text-xs text-muted-foreground">
        Vidzi asks AniList only about this entry and loads its cover from there. The names of your
        files are never sent to AniList.
      </p>
    </form>

    <form class="flex flex-col gap-4" @submit.prevent="submit">
      <div v-if="entry !== null" class="flex items-start gap-3">
        <CoverImage :key="fetchCount" :cover-url="entry.coverUrl" class="h-24 w-17" />
        <div class="flex min-w-0 flex-1 flex-col gap-1.5">
          <Label :for="`${id}-title`">Title</Label>
          <Input
            :id="`${id}-title`"
            :model-value="title"
            :readonly="isFetching || isSaving"
            autocomplete="off"
            :aria-invalid="isTitleTooShort"
            :aria-describedby="`${id}-title-help`"
            @update:model-value="title = String($event)"
          />
          <div :id="`${id}-title-help`" class="flex flex-col gap-1 text-xs text-muted-foreground">
            <p v-if="isTitleTooShort" class="text-destructive">
              Discord needs a title of at least 2 characters.
            </p>
            <p v-if="isEntryShared">
              Another folder or file uses the same AniList entry; its title changes too.
            </p>
            <p v-if="entry.coverUrl === null">
              This entry has no cover, so Discord shows no picture.
            </p>
          </div>
          <Button
            v-if="isEntryOptional"
            type="button"
            variant="outline"
            size="sm"
            class="self-start"
            :disabled="isSaving"
            @click="removeAndFocusLink"
          >
            Remove entry
          </Button>
        </div>
      </div>

      <slot v-if="entry !== null || isEntryOptional" :is-saving="isSaving" />

      <div v-if="saveError !== null" role="alert" class="flex flex-col gap-1 text-sm text-destructive">
        <p>Could not save:</p>
        <!-- Monospaced and with its line breaks: it can be about a pattern and point at a place in it. -->
        <p class="font-mono text-xs wrap-anywhere whitespace-pre-wrap">
          {{ saveError }}
        </p>
      </div>
      <div class="flex gap-2">
        <Button v-if="entry !== null || isEntryOptional" type="submit" size="sm" :disabled="!canSave">
          <LoaderCircle v-if="isSaving" class="animate-spin" />
          {{ isSaving ? 'Saving…' : 'Save' }}
        </Button>
        <Button type="button" variant="outline" size="sm" @click="cancel">
          Cancel
        </Button>
      </div>
    </form>
  </div>
</template>
