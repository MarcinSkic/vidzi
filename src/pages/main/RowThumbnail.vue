<script setup lang="ts">
import { computed, ref } from 'vue'
import { thumbnailUrl } from '@/services/tauri'
import { useThumbnailsStore } from '@/stores/thumbnails'

const props = defineProps<{
  /** `null` = there is no picture, so nothing is asked for. */
  scrobbleId: string | null
  /** What the row is about. In Files and Folders it stays the same when a new play changes the scrobble. */
  rowKey: string
}>()

const thumbnails = useThumbnailsStore()

const url = computed(() => props.scrobbleId === null
  ? null
  : thumbnailUrl(props.scrobbleId, thumbnails.version))

/** What a failure belongs to: the same address is tried again only with a new `attempt`. */
const request = computed(() => `${url.value} ${thumbnails.attempt}`)
const failedRequest = ref<string | null>(null)
</script>

<template>
  <!-- The box is always there, so that the names line up. The negative margin keeps the rows as low as
       without pictures. -->
  <div class="-my-2.5 h-10 w-12 shrink-0">
    <!-- `key`: an element with a new address shows the old picture until the new one comes. That is
         right for a newer picture of the same row, but not for another row.
         Posters are cut at the bottom rather than at the top, where faces are.
         `data-thumbnail`: `useThumbnailPopup.ts` enlarges it under the mouse. -->
    <img
      v-if="url !== null && failedRequest !== request"
      :key="rowKey"
      :src="url"
      alt=""
      loading="lazy"
      data-thumbnail
      class="size-full rounded-sm object-cover object-[center_25%]"
      @error="failedRequest = request"
    >
  </div>
</template>
