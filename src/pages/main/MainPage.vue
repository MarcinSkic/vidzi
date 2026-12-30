<script setup lang="ts">
import type { PaginationState, SortingState } from '@tanstack/vue-table'
import { FolderOpen, ScrollText } from '@lucide/vue'
import { onMounted, ref } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { errorMessage } from '@/lib/errors'
import { getAppName, logError, openDataDir, openLogDir } from '@/services/tauri'
import { useStatsStore } from '@/stores/stats'
import { useStatusStore } from '@/stores/status'
import { filesColumns, historyColumns } from './columns'
import CsvImportButton from './CsvImportButton.vue'
import DataTable from './DataTable.vue'
import FiltersForm from './FiltersForm.vue'
import StatusCard from './StatusCard.vue'
import ThemeSwitch from './ThemeSwitch.vue'
import TotalTime from './TotalTime.vue'

const statusStore = useStatusStore()
const stats = useStatsStore()

const appName = ref('Vidzi')

onMounted(() => {
  void loadAppName()
  void statusStore.start()
  void stats.start()
})

async function loadAppName(): Promise<void> {
  try {
    appName.value = await getAppName()
  }
  catch (error) {
    logError(`Reading the app name failed: ${errorMessage(error)}`)
  }
}

async function openFolder(open: () => Promise<void>, what: string): Promise<void> {
  try {
    await open()
  }
  catch (error) {
    const message = errorMessage(error)
    logError(`Opening the ${what} folder failed: ${message}`)
    toast.error(`Could not open the ${what} folder: ${message}`)
  }
}

// Typed handlers: the generic DataTable emits the TanStack state for the store actions.
function onHistoryPagination(next: PaginationState): void {
  void stats.setHistoryPagination(next)
}
function onHistorySorting(next: SortingState): void {
  void stats.setHistorySorting(next)
}
function onFilesPagination(next: PaginationState): void {
  void stats.setFilesPagination(next)
}
function onFilesSorting(next: SortingState): void {
  void stats.setFilesSorting(next)
}
</script>

<template>
  <main class="mx-auto flex max-w-6xl flex-col gap-4 p-4">
    <header class="flex flex-wrap items-center justify-between gap-2">
      <h1 class="text-xl font-semibold">
        {{ appName }}
      </h1>
      <div class="flex flex-wrap gap-2">
        <CsvImportButton />
        <Button variant="outline" size="sm" @click="openFolder(openDataDir, 'data')">
          <FolderOpen />
          Open data folder
        </Button>
        <Button variant="outline" size="sm" @click="openFolder(openLogDir, 'logs')">
          <ScrollText />
          Open logs folder
        </Button>
        <ThemeSwitch />
      </div>
    </header>

    <StatusCard />

    <FiltersForm />

    <Alert v-if="stats.loadError" variant="destructive">
      <AlertDescription>{{ stats.loadError }}</AlertDescription>
    </Alert>

    <TotalTime />

    <Tabs default-value="history">
      <TabsList>
        <TabsTrigger value="history">
          History
        </TabsTrigger>
        <TabsTrigger value="files">
          Files
        </TabsTrigger>
      </TabsList>
      <TabsContent value="history">
        <DataTable
          :columns="historyColumns"
          :data="stats.history.items"
          :total="stats.history.total"
          :pagination="stats.historyPagination"
          :sorting="stats.historySorting"
          :is-loading="stats.isLoading"
          rows-label="scrobbles"
          @update:pagination="onHistoryPagination"
          @update:sorting="onHistorySorting"
        />
      </TabsContent>
      <TabsContent value="files">
        <DataTable
          :columns="filesColumns"
          :data="stats.files.items"
          :total="stats.files.total"
          :pagination="stats.filesPagination"
          :sorting="stats.filesSorting"
          :is-loading="stats.isLoading"
          rows-label="files"
          @update:pagination="onFilesPagination"
          @update:sorting="onFilesSorting"
        />
      </TabsContent>
    </Tabs>
  </main>
</template>
