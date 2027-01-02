<script setup lang="ts">
import { Eye, EyeOff } from '@lucide/vue'
import { onMounted, onUnmounted, ref } from 'vue'
import { Button } from '@/components/ui/button'
import { errorMessage } from '@/lib/errors'
import { logError, onWindowShown } from '@/services/tauri'
import SettingField from './SettingField.vue'

defineProps<{
  /** The saved one. */
  password: string
}>()

const isShown = ref(false)

let unlisten: (() => void) | null = null
let isUnmounted = false

// Closing the window only hides it, so the password would still be there when it is opened again.
onMounted(async () => {
  try {
    const stopListening = await onWindowShown(() => {
      isShown.value = false
    })
    if (isUnmounted)
      stopListening()
    else
      unlisten = stopListening
  }
  catch (error) {
    logError(`Subscribing to the window for the password failed: ${errorMessage(error)}`)
  }
})

onUnmounted(() => {
  isUnmounted = true
  unlisten?.()
})

/** Any text can be a password, also with spaces around it. */
function unchanged(text: string): string {
  return text
}
</script>

<template>
  <SettingField
    setting="vlcPassword"
    label="VLC password"
    class="w-56"
    :type="isShown ? 'text' : 'password'"
    :value="password"
    :format="unchanged"
    :parse="unchanged"
  >
    <Button
      type="button"
      variant="outline"
      size="icon-sm"
      :aria-pressed="isShown"
      aria-label="Show the password"
      :title="isShown ? 'Hide the password' : 'Show the password'"
      @click="isShown = !isShown"
    >
      <EyeOff v-if="isShown" />
      <Eye v-else />
    </Button>
    <template #help>
      The same as the password of "Lua HTTP" in VLC.
    </template>
  </SettingField>
</template>
