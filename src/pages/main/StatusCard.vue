<script setup lang="ts">
import { CircleCheck, TriangleAlert } from '@lucide/vue'
import { computed } from 'vue'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Progress } from '@/components/ui/progress'
import { formatDuration } from '@/lib/time'
import { useStatusStore } from '@/stores/status'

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

const progressText = computed(() => {
  if (!status.value)
    return ''
  return `${formatDuration(status.value.scrobbleDuration)} / ${formatDuration(status.value.totalDuration)}`
})
</script>

<template>
  <Card>
    <CardHeader class="pb-2">
      <CardTitle class="text-base">
        {{ status?.message ?? (statusStore.isLoading ? 'Loading status…' : 'Status unavailable') }}
      </CardTitle>
    </CardHeader>
    <CardContent class="flex flex-col gap-3">
      <p v-if="statusStore.loadError" class="text-sm text-destructive">
        {{ statusStore.loadError }}
      </p>

      <div v-if="status && currentName !== null" class="flex flex-col gap-2">
        <p class="truncate font-medium" :title="currentName">
          {{ currentName }}
        </p>
        <Progress v-if="progressPercent !== null" :model-value="progressPercent" class="h-2" />
        <p class="flex items-center gap-1 text-sm tabular-nums text-muted-foreground">
          {{ progressText }}
          <CircleCheck v-if="status.currentScrobbleSaved" class="size-4 text-green-600" aria-label="Saved" />
        </p>
      </div>
      <p v-else-if="status" class="text-sm text-muted-foreground">
        Nothing is being scrobbled.
      </p>

      <Alert v-for="warning in status?.warnings ?? []" :key="warning">
        <TriangleAlert />
        <AlertTitle>Warning</AlertTitle>
        <AlertDescription>{{ warning }}</AlertDescription>
      </Alert>
    </CardContent>
  </Card>
</template>
