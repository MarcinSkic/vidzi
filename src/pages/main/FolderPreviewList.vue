<script setup lang="ts">
import type { PreviewFile } from '@/types/discord'
import { computed, useId } from 'vue'
import { summarizePreview, usesField } from './folderPreview'

const props = defineProps<{
  files: PreviewFile[]
  /** The templates that gave the lines of `files`. */
  line1: string
  line2: string
}>()

const id = useId()

const summary = computed(() => summarizePreview(props.files, props.line1, props.line2))
const hasSecondLine = computed(() => props.line2.trim() !== '')
const isTitleUsed = computed(() => usesField(props.line1, 'title') || usesField(props.line2, 'title'))
</script>

<template>
  <div class="flex flex-col gap-1.5 text-sm">
    <div role="status" class="flex flex-col gap-1.5">
      <p :id="`${id}-summary`">
        {{ summary.text }}
      </p>
      <p v-if="summary.numbers !== null" class="wrap-anywhere">
        {{ summary.numbers }}
      </p>
      <p v-if="summary.repeated !== null" class="wrap-anywhere">
        Same number in several files: {{ summary.repeated }}
      </p>
    </div>
    <ul v-if="summary.files.length > 0" :aria-labelledby="`${id}-summary`" class="flex flex-col gap-1.5 text-xs">
      <li v-for="file in summary.files" :key="file.name" class="wrap-anywhere">
        <p class="text-muted-foreground">
          {{ file.name }}
        </p>
        <p class="pl-3">
          <span aria-hidden="true">→ </span>
          <strong v-if="file.line1 === null">nothing shown</strong>
          <template v-else>
            {{ file.line1 }}
            <template v-if="file.line2 !== null">
              / {{ file.line2 }}
            </template>
            <span v-else-if="hasSecondLine" class="text-muted-foreground">(no second line)</span>
          </template>
        </p>
      </li>
      <li v-if="summary.rest > 0" class="text-muted-foreground">
        and {{ summary.rest }} more
      </li>
    </ul>
    <p v-if="isTitleUsed && summary.files.length > 0" class="text-xs text-muted-foreground">
      ‹title› stands for the title written in the file, which is known only while it plays. Not every
      file has one.
    </p>
  </div>
</template>
