<script setup lang="ts">
import type { AnilistEntry, DiscordFolder } from '@/types/discord'
import { computed, onMounted, useId, useTemplateRef } from 'vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useDiscordStore } from '@/stores/discord'
import AnilistForm from './AnilistForm.vue'
import { summarizeEpisodes } from './episodePreview'
import { useEpisodePreview } from './useEpisodePreview'

const props = defineProps<{
  folder: DiscordFolder
}>()

const emit = defineEmits<{
  close: []
}>()

const discord = useDiscordStore()
const id = useId()
const form = useTemplateRef('form')

const defaultEpisodeRegex = computed(() => discord.config?.defaultEpisodeRegex ?? null)

// An error of the preview does not stop the save: it can also mean an unplugged disk, and Rust checks
// the pattern before saving anything.
const {
  episodeRegex,
  preview,
  previewError,
  isPreviewing,
  loadPreview,
  typeRegex,
  setRegex,
} = useEpisodePreview(props.folder.episodeRegex, regex => discord.previewFolder(props.folder.path, regex))

const summary = computed(() => preview.value && summarizeEpisodes(preview.value))

onMounted(() => {
  form.value?.focusFirstField()
  // Without an entry the pattern is not shown yet; fetching one loads the preview.
  if (props.folder.anilist !== null)
    void loadPreview()
})

function restoreDefaultRegex(): void {
  if (defaultEpisodeRegex.value === null)
    return
  setRegex(defaultEpisodeRegex.value)
  // The clicked button disappears, and the focus would be lost.
  document.getElementById(`${id}-regex`)?.focus()
}

async function save(entry: AnilistEntry): Promise<void> {
  await discord.setFolderAnilist(props.folder.path, entry, episodeRegex.value)
}
</script>

<template>
  <div role="group" :aria-label="`AniList for ${folder.path}`" class="rounded-md bg-muted/50 p-3">
    <AnilistForm
      ref="form"
      v-slot="{ isSaving }"
      :path="folder.path"
      :initial-entry="folder.anilist"
      :save="save"
      @fetched="loadPreview"
      @close="emit('close')"
    >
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
    </AnilistForm>
  </div>
</template>
