<script setup lang="ts">
import { formatDuration } from '@/lib/time'
import { useStatsStore } from '@/stores/stats'

const stats = useStatsStore()
</script>

<template>
  <dl class="flex flex-wrap gap-x-8 gap-y-1 text-sm">
    <div class="flex gap-2">
      <dt class="text-muted-foreground">
        Total video length
      </dt>
      <dd class="font-medium tabular-nums">
        {{ formatDuration(stats.totalTime?.totalVideoDuration ?? null) }}
      </dd>
    </div>
    <div class="flex gap-2">
      <dt class="text-muted-foreground">
        Total watched time
      </dt>
      <dd class="font-medium tabular-nums">
        {{ formatDuration(stats.totalTime?.totalScrobbleDuration ?? null) }}
      </dd>
    </div>
  </dl>
</template>
