<script setup lang="ts">
import { useThumbnailPopup } from './useThumbnailPopup'

// One for all lists.
const popup = useThumbnailPopup()
</script>

<template>
  <Teleport to="body">
    <!-- The same address as in the row, so nothing is downloaded. A ring instead of a border, which
         would take its width from the picture. -->
    <img
      v-if="popup !== null"
      :key="popup.url"
      :src="popup.url"
      alt=""
      decoding="sync"
      class="pointer-events-none fixed z-50 max-w-none rounded-md bg-popover shadow-md ring-1 ring-border"
      :style="{
        left: `${popup.left}px`,
        top: `${popup.top}px`,
        width: `${popup.width}px`,
        height: `${popup.height}px`,
      }"
    >
  </Teleport>
</template>
