<script setup lang="ts">
import { LoaderCircle } from '@lucide/vue'
import { computed, useId } from 'vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { formatLocalDateTime } from '@/lib/time'
import { useStatsStore } from '@/stores/stats'
import { freedEntries } from './entryEffects'
import { canFiltersSplitFile, countLabel, fileNameOfRow } from './scrobbleSelection'
import { useScrobbleDialog } from './useScrobbleDialog'

const emit = defineEmits<{
  /** The menu that opened the dialog is gone; the parent knows where the focus can go. */
  returnFocus: []
}>()

const stats = useStatsStore()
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
  open,
  onOpenChange,
  run,
} = useScrobbleDialog()

defineExpose({ open })

/** An entry still needed by other scrobbles stays, so there is nothing to ask about. */
const entriesToDelete = computed(() => freedEntries(ownEntries.value))

async function deleteChosen(): Promise<void> {
  await run(async (target) => {
    const count = await stats.deleteScrobbles(target, changesEntries.value)
    toast.success(`Deleted ${countLabel(count)}.`)
  })
}

/** Not the button that deletes: Enter pressed by mistake must do no harm. */
function focusCancel(): void {
  document.getElementById(`${id}-cancel`)?.focus()
}
</script>

<template>
  <Dialog :open="isOpen" @update:open="onOpenChange">
    <DialogContent
      v-if="selection !== null"
      class="max-h-[calc(100dvh-2rem)] grid-cols-[minmax(0,1fr)] overflow-y-auto"
      @open-auto-focus.prevent="focusCancel"
      @close-auto-focus.prevent="emit('returnFocus')"
    >
      <DialogHeader>
        <DialogTitle>Delete {{ countLabel(affectedCount) }}?</DialogTitle>
        <DialogDescription>
          This cannot be undone. The file on the disk stays.
        </DialogDescription>
      </DialogHeader>
      <div class="flex flex-col gap-1 text-sm wrap-anywhere">
        <p class="font-medium">
          {{ fileNameOfRow(selection.row) }}
        </p>
        <template v-if="selection.row.kind === 'scrobble'">
          <p v-if="selection.row.scrobble.title">
            {{ selection.row.scrobble.title }}
          </p>
          <p v-if="selection.row.scrobble.playedAt !== null" class="text-muted-foreground">
            {{ formatLocalDateTime(selection.row.scrobble.playedAt) }}
          </p>
        </template>
        <p v-else-if="canFiltersSplitFile(selection.row.filters)" class="text-muted-foreground">
          Only the plays that match the current filters.
        </p>
      </div>
      <div v-if="otherMatchingCount > 0" class="flex items-center gap-2">
        <Checkbox :id="`${id}-matching`" v-model="includesMatching" :disabled="isWorking" />
        <Label :for="`${id}-matching`" class="font-normal">
          Also delete {{ countLabel(otherMatchingCount) }} with the same file name and title
        </Label>
      </div>
      <div v-if="entriesToDelete > 0" class="flex items-center gap-2">
        <Checkbox :id="`${id}-entries`" v-model="changesEntries" :disabled="isWorking" />
        <Label :for="`${id}-entries`" class="font-normal">
          {{ entriesToDelete === 1
            ? 'Also delete the AniList entry of this file, which has no other scrobbles'
            : `Also delete the AniList entries of ${entriesToDelete} files, which have no other scrobbles` }}
        </Label>
      </div>
      <p v-if="workError !== null" role="alert" class="text-sm wrap-anywhere text-destructive">
        Could not delete: {{ workError }}
      </p>
      <div class="flex gap-2">
        <Button variant="destructive" size="sm" :disabled="isWorking" @click="deleteChosen">
          <LoaderCircle v-if="isWorking" class="animate-spin" />
          {{ isWorking ? 'Deleting…' : `Delete ${countLabel(affectedCount)}` }}
        </Button>
        <Button :id="`${id}-cancel`" variant="outline" size="sm" @click="onOpenChange(false)">
          Cancel
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
