<script setup lang="ts">
import type { SelectedRow } from './scrobbleSelection'
import { LoaderCircle } from '@lucide/vue'
import { computed, useId } from 'vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { errorMessage } from '@/lib/errors'
import { logError, pickFile } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import { useStatsStore } from '@/stores/stats'
import LinkButton from './LinkButton.vue'
import { isFilePath } from './pathLink'
import { canFiltersSplitFile, countLabel } from './scrobbleSelection'
import { useScrobbleDialog } from './useScrobbleDialog'
import { useScrobbleDraft } from './useScrobbleDraft'

const emit = defineEmits<{
  /** The menu that opened the dialog is gone; the parent knows where the focus can go. */
  returnFocus: []
}>()

defineExpose({ open })

const stats = useStatsStore()
const discord = useDiscordStore()
const id = useId()
const {
  isOpen,
  isWorking,
  workError,
  selection,
  includesMatching,
  otherMatchingCount,
  affectedCount,
  ownEntries,
  changesEntries,
  open: openDialog,
  onOpenChange,
  run,
} = useScrobbleDialog()

const {
  draft,
  hasSeveralTitles,
  hasSeveralLocations,
  keepsLocations,
  hasLink,
  changes,
  hasChanges,
  fileNameError,
  locationError,
  effects,
  entriesLabel,
  start,
  setFileName,
  setLocation,
  setReplacesLocations,
  toggleLink,
} = useScrobbleDraft(() => ({
  summary: selection.value?.summary ?? null,
  isWidest: selection.value?.row.kind === 'file' || includesMatching.value,
  ownEntries: ownEntries.value,
  config: discord.config,
}))

const canSave = computed(() => !isWorking.value && hasChanges.value
  && fileNameError.value === null && locationError.value === null)

async function open(row: SelectedRow): Promise<void> {
  if (await openDialog(row) && selection.value !== null)
    start(selection.value.row, selection.value.summary)
}

async function chooseFile(): Promise<void> {
  try {
    const { location } = draft.value
    const path = await pickFile(isFilePath(location)
      ? location
      : null)
    if (path !== null)
      setLocation(path)
  }
  catch (error) {
    logError('Choosing the file of a scrobble failed')
    toast.error(`Could not choose a file: ${errorMessage(error)}`)
  }
}

async function save(): Promise<void> {
  if (!canSave.value)
    return
  await run(async (target) => {
    const count = await stats.editScrobbles(target, { ...changes.value, updateAnilist: changesEntries.value })
    toast.success(`Changed ${countLabel(count)}.`)
  })
}

function focusFirstField(): void {
  document.getElementById(`${id}-file-name`)?.focus()
}
</script>

<template>
  <Dialog :open="isOpen" @update:open="onOpenChange">
    <DialogContent
      v-if="selection !== null"
      class="max-h-[calc(100dvh-2rem)] grid-cols-[minmax(0,1fr)] overflow-y-auto"
      @open-auto-focus.prevent="focusFirstField"
      @close-auto-focus.prevent="emit('returnFocus')"
    >
      <DialogHeader>
        <DialogTitle>Edit {{ countLabel(affectedCount) }}</DialogTitle>
        <DialogDescription>
          {{ selection.row.kind === 'file' && canFiltersSplitFile(selection.row.filters)
            ? 'Only the plays of this file that match the current filters change.'
            : 'Only the history changes, not the file on the disk.' }}
        </DialogDescription>
      </DialogHeader>
      <form class="flex flex-col gap-4" @submit.prevent="save">
        <div class="flex gap-1">
          <div class="flex min-w-0 flex-1 flex-col gap-4">
            <div class="flex flex-col gap-1.5">
              <Label :for="`${id}-file-name`">File name</Label>
              <Input
                :id="`${id}-file-name`"
                :model-value="draft.fileName"
                :readonly="isWorking"
                spellcheck="false"
                autocomplete="off"
                :aria-invalid="fileNameError !== null"
                :aria-describedby="fileNameError !== null ? `${id}-file-name-error` : undefined"
                @update:model-value="setFileName(String($event))"
              />
              <p v-if="fileNameError !== null" :id="`${id}-file-name-error`" class="text-xs text-destructive">
                {{ fileNameError }}
              </p>
            </div>
            <div class="flex flex-col gap-1.5">
              <Label :for="`${id}-location`">Path</Label>
              <div v-if="hasSeveralLocations" class="flex items-center gap-2">
                <Checkbox
                  :id="`${id}-replace-locations`"
                  :model-value="draft.shouldReplaceLocations"
                  :disabled="isWorking"
                  @update:model-value="setReplacesLocations($event === true)"
                />
                <Label :for="`${id}-replace-locations`" class="font-normal">
                  These scrobbles have different paths; replace all of them
                </Label>
              </div>
              <div class="flex gap-2">
                <Input
                  :id="`${id}-location`"
                  class="min-w-0 flex-1"
                  :model-value="keepsLocations ? '' : draft.location"
                  :readonly="isWorking"
                  :disabled="keepsLocations"
                  spellcheck="false"
                  autocomplete="off"
                  :placeholder="keepsLocations ? 'Different paths' : 'No path'"
                  :aria-invalid="locationError !== null"
                  :aria-describedby="locationError !== null ? `${id}-location-error` : undefined"
                  @update:model-value="setLocation(String($event))"
                />
                <Button type="button" variant="outline" :disabled="keepsLocations || isWorking" @click="chooseFile">
                  Choose…
                </Button>
              </div>
              <p v-if="locationError !== null" :id="`${id}-location-error`" class="text-xs text-destructive">
                {{ locationError }}
              </p>
              <p v-if="keepsLocations && hasLink && draft.isLinked" class="text-xs text-muted-foreground">
                A new file name also changes the end of each path; the folders stay.
              </p>
            </div>
          </div>
          <LinkButton
            v-if="hasLink"
            class="pt-10 pb-5"
            :model-value="draft.isLinked"
            :disabled="isWorking"
            @update:model-value="toggleLink"
          />
        </div>
        <div class="flex flex-col gap-1.5">
          <Label :for="`${id}-title`">Title</Label>
          <div v-if="hasSeveralTitles" class="flex items-center gap-2">
            <Checkbox :id="`${id}-replace-titles`" v-model="draft.shouldReplaceTitles" :disabled="isWorking" />
            <Label :for="`${id}-replace-titles`" class="font-normal">
              These scrobbles have different titles; replace all of them
            </Label>
          </div>
          <Input
            :id="`${id}-title`"
            v-model="draft.title"
            :readonly="isWorking"
            :disabled="hasSeveralTitles && !draft.shouldReplaceTitles"
            spellcheck="false"
            autocomplete="off"
            placeholder="No title"
          />
        </div>
        <div v-if="otherMatchingCount > 0" class="flex items-center gap-2">
          <Checkbox :id="`${id}-matching`" v-model="includesMatching" :disabled="isWorking" />
          <Label :for="`${id}-matching`" class="font-normal">
            Also change {{ countLabel(otherMatchingCount) }} with the same file name and title
          </Label>
        </div>
        <div v-if="entriesLabel !== null" class="flex flex-col gap-1.5">
          <div class="flex items-center gap-2">
            <Checkbox :id="`${id}-entries`" v-model="changesEntries" :disabled="isWorking" />
            <Label :for="`${id}-entries`" class="font-normal">{{ entriesLabel }}</Label>
          </div>
          <p v-if="changesEntries && effects.isOutsideFolders" class="text-xs text-muted-foreground">
            The new path is in none of the folders on the Discord list, so its entry will work only
            after you add the folder.
          </p>
        </div>
        <p v-if="workError !== null" role="alert" class="text-sm wrap-anywhere text-destructive">
          Could not save: {{ workError }}
        </p>
        <div class="flex gap-2">
          <Button type="submit" size="sm" :disabled="!canSave">
            <LoaderCircle v-if="isWorking" class="animate-spin" />
            {{ isWorking ? 'Saving…' : 'Save' }}
          </Button>
          <Button type="button" variant="outline" size="sm" @click="onOpenChange(false)">
            Cancel
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
