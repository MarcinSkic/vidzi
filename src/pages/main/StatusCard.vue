<script setup lang="ts">
import { CircleCheck, Pause, Play, TriangleAlert } from '@lucide/vue'
import { computed } from 'vue'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { useStatusStore } from '@/stores/status'
import AddFolderButton from './AddFolderButton.vue'
import CurrentScrobble from './CurrentScrobble.vue'
import ScrobbleAnilistButton from './ScrobbleAnilistButton.vue'
import { progressPercent, progressText } from './scrobbleDisplay'
import { isMessageShown, isNothingScrobbledShown } from './statusMessages'

const emit = defineEmits<{
  editAnilist: [path: string, opener: HTMLElement]
  addFolder: [folders: string[], opener: HTMLElement]
}>()

const PLAYER_NAMES = { vlc: 'VLC', mpv: 'mpv' }

const statusStore = useStatusStore()

const status = computed(() => statusStore.status)

const message = computed(() => status.value?.message
  ?? (statusStore.isLoading ? 'Loading status…' : 'Status unavailable'))
const isBarShown = computed(() => status.value !== null && status.value.currentScrobble !== null
  && progressPercent(status.value.scrobbleDuration, status.value.totalDuration) !== null)
const isTitleShown = computed(() => isMessageShown(message.value, isBarShown.value))

const otherScrobbles = computed(() => status.value?.otherScrobbles ?? [])
</script>

<template>
  <!-- The thick edge and the gap below keep the card apart from the filters, which look alike. -->
  <Card class="mb-4 border-l-4" :class="status?.currentScrobble ? 'border-l-primary' : 'border-l-muted-foreground/50'">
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

      <CurrentScrobble
        v-if="status && status.currentScrobble !== null"
        :scrobble="status.currentScrobble"
        :discord="status.discord"
        :watched="status.scrobbleDuration"
        :total="status.totalDuration"
        :is-saved="status.currentScrobbleSaved"
        :required-share="status.percentageRequiredToScrobble"
      >
        <template #titleEnd>
          <AddFolderButton
            :scrobble="status.currentScrobble"
            @add-folder="(folders, opener) => emit('addFolder', folders, opener)"
          />
          <ScrobbleAnilistButton
            :scrobble="status.currentScrobble"
            @edit-anilist="(path, opener) => emit('editAnilist', path, opener)"
          />
        </template>
      </CurrentScrobble>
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
