<script setup lang="ts">
import type { SettingsView } from '@/types/settings'
import { TriangleAlert } from '@lucide/vue'
import { computed, useTemplateRef } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { errorMessage } from '@/lib/errors'
import { logError, pickDatabaseFile } from '@/services/tauri'
import SettingField from './SettingField.vue'
import { formatDbPath, parseDbPath } from './settingValues'

const props = defineProps<{
  settings: SettingsView
}>()

const field = useTemplateRef('field')
let isPicking = false

/** Written by hand, it can also be empty, which means the same as none. */
const savedPath = computed(() => props.settings.dbPath || null)

async function pick(): Promise<void> {
  // The button is not disabled, because it would lose the focus.
  if (isPicking)
    return
  isPicking = true
  try {
    const path = await pickDatabaseFile(savedPath.value ?? props.settings.activeDbPath)
    if (path !== null)
      void field.value?.enter(path)
  }
  catch (error) {
    // Without the message, which can quote the user's path: that must not get into the log.
    logError('Choosing the database file failed')
    toast.error(`Could not choose the file: ${errorMessage(error)}`)
  }
  finally {
    isPicking = false
  }
}

function useDefault(): void {
  // The clicked button disappears after the save, and the focus would be lost.
  field.value?.focus()
  void field.value?.enter('')
}
</script>

<template>
  <div class="flex flex-col gap-3">
    <SettingField
      ref="field"
      setting="dbPath"
      label="Database file"
      class="min-w-64 flex-1"
      :placeholder="settings.defaultDbPath"
      :value="savedPath"
      :format="formatDbPath"
      :parse="parseDbPath"
    >
      <Button type="button" variant="outline" size="sm" @click="pick">
        Choose file
      </Button>
      <Button v-if="savedPath !== null" type="button" variant="outline" size="sm" @click="useDefault">
        Use default
      </Button>
      <template #help>
        Your scrobbles are not moved: another file starts with what is already in it. To start with an
        empty database, type the path of a file that does not exist yet, in a folder that does. Leave
        empty for the default file.
      </template>
    </SettingField>
    <p class="text-sm wrap-anywhere">
      In use now: <span class="select-all">{{ settings.activeDbPath }}</span>
    </p>
    <Alert v-if="settings.isRestartNeeded">
      <TriangleAlert />
      <AlertTitle>Restart needed</AlertTitle>
      <AlertDescription>
        Vidzi goes on using the file above until it is restarted. Right-click its tray icon, choose
        "Quit" and start Vidzi again.
      </AlertDescription>
    </Alert>
  </div>
</template>
