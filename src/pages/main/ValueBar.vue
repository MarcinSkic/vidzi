<script setup lang="ts">
defineProps<{
  /** The length of the bar, from 0 (no bar) to 1. */
  share: number
}>()
</script>

<template>
  <!-- Spans, because the chart has it inside a button. The text may be longer than the bar. -->
  <span class="relative block pl-2 text-left whitespace-nowrap tabular-nums">
    <span
      v-if="share > 0"
      aria-hidden="true"
      class="absolute inset-y-0 left-0 rounded-r-sm bg-chart-bar"
      :style="{ width: `${share * 100}%` }"
    />
    <span class="relative"><slot /></span>
  </span>
</template>
