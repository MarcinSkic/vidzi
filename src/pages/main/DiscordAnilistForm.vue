<script setup lang="ts">
import type { DiscordFolder } from '@/types/discord'
import { LoaderCircle } from '@lucide/vue'
import { computed, onMounted, useId } from 'vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useDiscordStore } from '@/stores/discord'
import AnilistCover from './AnilistCover.vue'
import { isUsedElsewhere } from './anilistEntries'
import { summarizeEpisodes } from './episodePreview'
import { useAnilistForm } from './useAnilistForm'

const props = defineProps<{
  folder: DiscordFolder
}>()

const emit = defineEmits<{
  close: []
}>()

const discord = useDiscordStore()
// Several forms can be open at once.
const id = useId()

const folders = computed(() => discord.config?.folders ?? [])
const defaultEpisodeRegex = computed(() => discord.config?.defaultEpisodeRegex ?? null)

const {
  link,
  entry,
  title,
  episodeRegex,
  preview,
  previewError,
  isPreviewing,
  isFetching,
  fetchError,
  isSaving,
  saveError,
  isTitleTooShort,
  isLinkUnused,
  canSave,
  typeRegex,
  setRegex,
  fetchFromAnilist,
  submit,
} = useAnilistForm({
  folder: props.folder,
  folders: () => folders.value,
  fetchEntry: discord.fetchEntry,
  previewEpisodes: regex => discord.previewFolder(props.folder.path, regex),
  save: (newEntry, regex) => discord.setFolderAnilist(props.folder.path, newEntry, regex),
  onSaved: () => emit('close'),
})

const summary = computed(() => preview.value && summarizeEpisodes(preview.value))

const isEntryShared = computed(() =>
  entry.value !== null && isUsedElsewhere(entry.value.id, props.folder.path, folders.value))

const linkDescription = computed(() => [
  fetchError.value !== null && `${id}-link-error`,
  isLinkUnused.value && !isFetching.value && `${id}-link-unused`,
  `${id}-link-help`,
].filter(Boolean).join(' '))

onMounted(() => {
  document.getElementById(entry.value === null
    ? `${id}-link`
    : `${id}-title`)?.focus()
})

function restoreDefaultRegex(): void {
  if (defaultEpisodeRegex.value === null)
    return
  setRegex(defaultEpisodeRegex.value)
  // The clicked button disappears, and the focus would be lost.
  document.getElementById(`${id}-regex`)?.focus()
}

function cancel(): void {
  // The save cannot be taken back, and its error would have nowhere to be shown.
  if (!isSaving.value)
    emit('close')
}
</script>

<template>
  <div role="group" :aria-label="`AniList for ${folder.path}`" class="flex flex-col gap-4 rounded-md bg-muted/50 p-3">
    <!-- Two forms, so that Enter fetches in the first field and saves in the others. -->
    <form class="flex flex-col gap-1.5" @submit.prevent="fetchFromAnilist">
      <Label :for="`${id}-link`">AniList link</Label>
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
        Press Fetch to use this link.
      </p>
      <p :id="`${id}-link-help`" class="text-xs text-muted-foreground">
        Vidzi asks AniList only about this entry and loads its cover from there. The names of your
        files are never sent to AniList.
      </p>
    </form>

    <form class="flex flex-col gap-4" @submit.prevent="submit">
      <template v-if="entry !== null">
        <div class="flex items-start gap-3">
          <AnilistCover :entry="entry" class="h-24 w-17" />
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
                Another folder uses the same AniList entry; its title changes too.
              </p>
              <p v-if="entry.coverUrl === null">
                This entry has no cover, so Discord shows no picture.
              </p>
            </div>
          </div>
        </div>

        <div class="flex flex-col gap-1.5">
          <Label :for="`${id}-regex`">Episode pattern (regex)</Label>
          <div class="flex gap-2">
            <Input
              :id="`${id}-regex`"
              class="min-w-0 flex-1 font-mono"
              :model-value="episodeRegex"
              :readonly="isSaving"
              spellcheck="false"
              autocomplete="off"
              :aria-invalid="previewError !== null"
              :aria-describedby="previewError !== null ? `${id}-regex-error ${id}-regex-help` : `${id}-regex-help`"
              @update:model-value="typeRegex(String($event))"
            />
            <Button
              v-if="defaultEpisodeRegex !== null && episodeRegex !== defaultEpisodeRegex"
              type="button"
              variant="outline"
              aria-label="Default episode pattern"
              @click="restoreDefaultRegex"
            >
              Default
            </Button>
          </div>
          <p :id="`${id}-regex-help`" class="text-xs text-muted-foreground">
            The first group in round brackets that matches is the episode number. Leave empty to show no
            number.
          </p>

          <p v-if="episodeRegex === ''" class="text-sm">
            No episode number is shown.
          </p>
          <!-- Monospaced and with its line breaks: the message points at the place with a `^`. -->
          <p
            v-else-if="previewError !== null"
            :id="`${id}-regex-error`"
            role="alert"
            class="font-mono text-xs wrap-anywhere whitespace-pre-wrap text-destructive"
          >
            {{ previewError }}
          </p>
          <!-- Pale while it still belongs to the previous pattern. -->
          <div v-else-if="summary" class="flex flex-col gap-1.5 text-sm" :class="isPreviewing && 'opacity-60'">
            <p role="status">
              {{ summary.text }}
            </p>
            <p v-if="summary.repeated !== null" class="wrap-anywhere">
              Same number in several files: {{ summary.repeated }}
            </p>
            <div v-if="summary.withoutNumber.length > 0">
              <p :id="`${id}-without-number`">
                Files without a number:
              </p>
              <ul :aria-labelledby="`${id}-without-number`" class="list-disc pl-5 text-xs text-muted-foreground">
                <li v-for="name in summary.withoutNumber" :key="name" class="wrap-anywhere">
                  {{ name }}
                </li>
                <li v-if="summary.withoutNumberRest > 0">
                  and {{ summary.withoutNumberRest }} more
                </li>
              </ul>
            </div>
          </div>
          <p v-else class="text-sm text-muted-foreground">
            Checking the files…
          </p>
        </div>

        <p class="text-xs text-muted-foreground">
          This also applies to subfolders without their own setting.
        </p>
      </template>

      <div v-if="saveError !== null" role="alert" class="flex flex-col gap-1 text-sm text-destructive">
        <p>Could not save:</p>
        <!-- As above, it can be about the pattern. -->
        <p class="font-mono text-xs wrap-anywhere whitespace-pre-wrap">
          {{ saveError }}
        </p>
      </div>
      <div class="flex gap-2">
        <Button v-if="entry !== null" type="submit" size="sm" :disabled="!canSave">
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
