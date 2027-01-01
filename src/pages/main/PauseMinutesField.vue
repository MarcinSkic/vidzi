<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import { MAX_PAUSE_MINUTES, parsePauseMinutes } from './pauseMinutes'

const props = defineProps<{
  /** The saved ones. */
  minutes: number
}>()

const discord = useDiscordStore()
const text = ref(String(props.minutes))
const isInvalid = computed(() => parsePauseMinutes(text.value) === null)

watch(() => props.minutes, (minutes) => {
  text.value = String(minutes)
})

/** After Enter or on leaving the field, not while typing: "15" must not save "1" first. */
async function save(): Promise<void> {
  const minutes = parsePauseMinutes(text.value)
  if (minutes === null || minutes === props.minutes)
    return
  try {
    await discord.setPauseMinutes(minutes)
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`Saving the time after a pause failed: ${message}`)
    toast.error(`Could not save the time after a pause: ${message}`)
  }
}
</script>

<template>
  <div class="flex flex-col gap-1.5">
    <div class="flex flex-wrap items-center gap-2">
      <Label for="discord-pause-minutes">Hide after a pause of</Label>
      <Input
        id="discord-pause-minutes"
        class="h-8 w-20"
        inputmode="numeric"
        autocomplete="off"
        :model-value="text"
        :aria-invalid="isInvalid"
        aria-describedby="discord-pause-help"
        @update:model-value="text = String($event)"
        @change="save"
      />
      <span class="text-sm">minutes</span>
    </div>
    <p id="discord-pause-help" class="text-sm" :class="isInvalid ? 'text-destructive' : 'text-muted-foreground'">
      <template v-if="isInvalid">
        Type a whole number from 0 to {{ MAX_PAUSE_MINUTES }}.
      </template>
      <template v-else>
        A paused file stays on Discord this long, without the progress bar. 0 hides it at once.
      </template>
    </p>
  </div>
</template>
