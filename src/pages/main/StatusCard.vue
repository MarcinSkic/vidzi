<script setup lang="ts">
import { CircleCheck, Pause, Play, TriangleAlert } from '@lucide/vue'
import { computed } from 'vue'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Progress } from '@/components/ui/progress'
import { formatDuration } from '@/lib/time'
import { useStatusStore } from '@/stores/status'
import { isMessageShown, isNothingScrobbledShown } from './statusMessages'

const PLAYER_NAMES = { vlc: 'VLC', mpv: 'mpv' }

const statusStore = useStatusStore()

const status = computed(() => statusStore.status)

const currentName = computed(() => {
  const scrobble = status.value?.currentScrobble
  return scrobble
    ? (scrobble.title ?? scrobble.fileName)
    : null
})

/** 0–100, or null while the length is unknown. */
const progressPercent = computed(() => {
  const watched = status.value?.scrobbleDuration ?? null
  const total = status.value?.totalDuration ?? null
  if (watched === null || total === null || total <= 0)
    return null
  return Math.min(100, (watched / total) * 100)
})

/** Where on the bar the file starts to count, 0–100. */
const thresholdPercent = computed(() => (status.value?.percentageRequiredToScrobble ?? 0) * 100)
// One decimal at most: 0.57 * 100 is 56.99999999999999.
const thresholdText = computed(() => `Counts as a scrobble at ${Math.round(thresholdPercent.value * 10) / 10}%`)

const message = computed(() => status.value?.message
  ?? (statusStore.isLoading ? 'Loading status…' : 'Status unavailable'))
const isTitleShown = computed(() => isMessageShown(
  message.value,
  currentName.value !== null && progressPercent.value !== null,
))

const otherScrobbles = computed(() => status.value?.otherScrobbles ?? [])

function progressText(watched: number | null, total: number | null): string {
  return `${formatDuration(watched)} / ${formatDuration(total)}`
}
</script>

<template>
  <Card>
    <CardHeader v-if="isTitleShown" class="pb-2">
      <CardTitle class="text-base">
        {{ message }}
      </CardTitle>
    </CardHeader>
    <!-- Without the header the content needs the top padding of the card. -->
    <CardContent class="flex flex-col gap-3" :class="{ 'pt-6': !isTitleShown }">
      <p v-if="statusStore.loadError" class="text-sm text-destructive">
        {{ statusStore.loadError }}
      </p>

      <div v-if="status && currentName !== null" class="flex flex-col gap-2">
        <p class="truncate font-medium" :title="currentName">
          {{ currentName }}
        </p>
        <div v-if="progressPercent !== null" class="relative">
          <Progress :model-value="progressPercent" class="h-2" />
          <!-- The line has the colour of the filled part; the gaps beside it separate the two. Both
               elements are centred on the threshold; `clamp` by half their width keeps them on the bar. -->
          <div
            class="absolute -inset-y-1 box-content w-0.5 -translate-x-1/2 border-x-2 border-background bg-primary"
            :style="{ left: `clamp(3px, ${thresholdPercent}%, 100% - 3px)` }"
          />
          <!-- Wider than the line, so it is easy to hover. -->
          <div
            class="absolute -inset-y-1 w-4 -translate-x-1/2"
            :style="{ left: `clamp(8px, ${thresholdPercent}%, 100% - 8px)` }"
            role="img"
            :aria-label="thresholdText"
            :title="thresholdText"
          />
        </div>
        <p class="flex items-center gap-1 text-sm tabular-nums text-muted-foreground">
          {{ progressText(status.scrobbleDuration, status.totalDuration) }}
          <CircleCheck v-if="status.currentScrobbleSaved" class="size-4 text-green-600" aria-label="Saved" />
        </p>
      </div>
      <p v-else-if="status && isNothingScrobbledShown(status.message)" class="text-sm text-muted-foreground">
        Nothing is being scrobbled.
      </p>

      <div v-if="otherScrobbles.length > 0" class="flex flex-col gap-1 text-sm">
        <p class="font-medium">
          Also open
        </p>
        <ul class="flex flex-col gap-1 text-muted-foreground">
          <!-- They have no id, and two windows may play the same file. -->
          <li v-for="(other, index) in otherScrobbles" :key="index" class="flex items-center gap-2">
            <Play v-if="other.isPlaying" class="size-4 shrink-0" aria-label="Playing" />
            <Pause v-else class="size-4 shrink-0" aria-label="Paused" />
            <span class="min-w-0 truncate" :title="other.name">{{ other.name }}</span>
            <span class="ml-auto shrink-0 tabular-nums">
              {{ PLAYER_NAMES[other.player] }} · {{ progressText(other.scrobbleDuration, other.totalDuration) }}
            </span>
            <CircleCheck v-if="other.saved" class="size-4 shrink-0 text-green-600" aria-label="Saved" />
          </li>
        </ul>
      </div>

      <Alert v-for="warning in status?.warnings ?? []" :key="warning">
        <TriangleAlert />
        <AlertTitle>Warning</AlertTitle>
        <AlertDescription>{{ warning }}</AlertDescription>
      </Alert>
    </CardContent>
  </Card>
</template>
