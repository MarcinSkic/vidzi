<script setup lang="ts">
import type { PaginationState, SortingState } from '@tanstack/vue-table'
import { computed } from 'vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { useStatsStore } from '@/stores/stats'
import { foldersColumns } from './columns'
import DataTable from './DataTable.vue'
import FolderGroupingSwitch from './FolderGroupingSwitch.vue'
import { withoutFolderText } from './withoutFolder'

const stats = useStatsStore()

const columns = computed(() => foldersColumns(stats.measure, stats.folders.items))
const withoutFolder = computed(() => withoutFolderText(stats.folders.withoutFolder))

// Typed handlers: the generic DataTable emits the TanStack state for the store actions.
function onPagination(next: PaginationState): void {
  void stats.setFoldersPagination(next)
}
function onSorting(next: SortingState): void {
  void stats.setFoldersSorting(next)
}
</script>

<template>
  <div class="flex flex-col gap-2">
    <div class="flex flex-wrap items-center justify-between gap-x-8 gap-y-2">
      <FolderGroupingSwitch />
      <p v-if="withoutFolder !== null && stats.foldersError === null" class="text-sm text-muted-foreground tabular-nums">
        {{ withoutFolder }}
      </p>
    </div>
    <!-- Instead of the table, whose rows would be those of other filters. -->
    <Alert v-if="stats.foldersError !== null" variant="destructive">
      <AlertDescription>{{ stats.foldersError }}</AlertDescription>
    </Alert>
    <DataTable
      v-else
      :columns="columns"
      :data="stats.folders.items"
      :total="stats.folders.total"
      :pagination="stats.foldersPagination"
      :sorting="stats.foldersSorting"
      :is-loading="stats.isLoading"
      rows-label="folders"
      :row-key="row => row.folder"
      @update:pagination="onPagination"
      @update:sorting="onSorting"
    />
  </div>
</template>
