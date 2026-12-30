<script setup lang="ts">
import { Download, LoaderCircle } from '@lucide/vue'
import { watch } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { useUpdateStore } from '@/stores/update'

/** One toast for the whole check: a new one with the same id replaces the previous one. */
const CHECK_TOAST_ID = 'update-check'

const updateStore = useUpdateStore()

// The answer to "Check for updates" in the tray menu, which also shows the window.
watch(() => updateStore.status, (status) => {
  if (status.kind === 'checking')
    toast.loading('Checking for updates…', { id: CHECK_TOAST_ID })
  else if (status.kind === 'upToDate')
    toast.success('This is the newest version.', { id: CHECK_TOAST_ID })
  else if (status.kind === 'checkFailed')
    toast.error(`Could not check for updates: ${status.error}`, { id: CHECK_TOAST_ID })
  else
    toast.dismiss(CHECK_TOAST_ID)
})

async function install(): Promise<void> {
  try {
    await updateStore.install()
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`Starting the update failed: ${message}`)
    toast.error(`Could not start the update: ${message}`)
  }
}
</script>

<template>
  <Alert v-if="updateStore.status.kind === 'available'">
    <Download />
    <AlertTitle>Version {{ updateStore.status.version }} is available</AlertTitle>
    <AlertDescription class="flex flex-col items-start gap-2">
      <p>
        Installing it restarts the app. A file that does not count as a scrobble yet starts from zero.
      </p>
      <p v-if="updateStore.status.error" class="text-destructive">
        The last attempt failed: {{ updateStore.status.error }}
      </p>
      <Button size="sm" @click="install">
        Install and restart
      </Button>
    </AlertDescription>
  </Alert>
  <Alert v-else-if="updateStore.status.kind === 'installing'">
    <LoaderCircle class="animate-spin" />
    <AlertTitle>Installing version {{ updateStore.status.version }}…</AlertTitle>
    <AlertDescription>The app will restart by itself, in the tray.</AlertDescription>
  </Alert>
</template>
