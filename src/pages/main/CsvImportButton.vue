<script setup lang="ts">
import { Upload } from '@lucide/vue'
import { ref } from 'vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { errorMessage } from '@/lib/errors'
import { importCsv, logError, pickCsvFile } from '@/services/tauri'
import { useStatsStore } from '@/stores/stats'
import { loadImportFolder, saveImportFolder } from './importFolder'

const stats = useStatsStore()

const isImporting = ref(false)

async function importFromFile(): Promise<void> {
  isImporting.value = true
  try {
    const path = await pickCsvFile(loadImportFolder())
    if (path === null)
      return
    // Before the import, so that a file to be corrected is found again after a failure.
    saveImportFolder(path)

    const count = await importCsv(path)
    toast.success(count === 1
      ? 'Imported 1 scrobble.'
      : `Imported ${count} scrobbles.`)
    await stats.refresh()
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`CSV import failed: ${message}`)
    toast.error(`CSV import failed: ${message}`)
  }
  finally {
    isImporting.value = false
  }
}
</script>

<template>
  <Button variant="outline" size="sm" :disabled="isImporting" @click="importFromFile">
    <Upload />
    {{ isImporting ? 'Importing…' : 'Import CSV' }}
  </Button>
</template>
