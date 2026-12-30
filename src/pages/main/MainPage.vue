<script setup lang="ts">
import type { PaginationState, SortingState } from '@tanstack/vue-table'
import type { DayRange } from '@/lib/periods'
import { FolderOpen, ScrollText } from '@lucide/vue'
import { computed, onMounted, ref, useTemplateRef } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { errorMessage } from '@/lib/errors'
import { formatLocalDay } from '@/lib/time'
import { getAppName, logError, openDataDir, openLogDir } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import { useStatsStore } from '@/stores/stats'
import { useStatusStore } from '@/stores/status'
import { useUpdateStore } from '@/stores/update'
import { filesColumns, historyColumns } from './columns'
import CsvImportButton from './CsvImportButton.vue'
import DataTable from './DataTable.vue'
import DiscordTab from './DiscordTab.vue'
import FiltersForm from './FiltersForm.vue'
import MeasureSwitch from './MeasureSwitch.vue'
import PeriodChart from './PeriodChart.vue'
import StatusCard from './StatusCard.vue'
import ThemeSwitch from './ThemeSwitch.vue'
import TotalTime from './TotalTime.vue'
import UpdateAlert from './UpdateAlert.vue'

const statusStore = useStatusStore()
const stats = useStatsStore()
const updateStore = useUpdateStore()
const discordStore = useDiscordStore()

const appName = ref('Vidzi')
const filtersForm = useTemplateRef('filtersForm')

const filesColumnsWithBars = computed(() => filesColumns(stats.measure, stats.files.items))
// Sorted by anything else, the days would be mixed.
const isHistoryByDay = computed(() => stats.historySorting[0]?.id === 'playedAt')

onMounted(() => {
  void loadAppName()
  void statusStore.start()
  void stats.start()
  void updateStore.start()
  void discordStore.start()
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

/** The days go through the form, so its fields always show the range of the chart. */
async function onPeriodSelected(days: DayRange | null): Promise<void> {
  await filtersForm.value?.setDays(days?.from, days?.to)
  // Nothing was loaded, and the message under the field can be off screen.
  if (stats.fileNameRegexError !== null)
    toast.error('Fix the file name regex first; until then the chart cannot change.')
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
  <main class="mx-auto flex max-w-6xl flex-col gap-4 p-4 wide:max-w-[1608px]">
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

    <UpdateAlert />

    <StatusCard />

    <!-- Hidden, not unmounted: the filters, sorting and pages stay when the user comes back. -->
    <Tabs default-value="statistics" :unmount-on-hide="false">
      <TabsList>
        <TabsTrigger value="statistics">
          Statistics
        </TabsTrigger>
        <TabsTrigger value="discord">
          Discord
        </TabsTrigger>
      </TabsList>
      <TabsContent value="statistics" class="mt-4">
        <div class="flex flex-col gap-4">
          <FiltersForm ref="filtersForm" />

          <Alert v-if="stats.loadError" variant="destructive">
            <AlertDescription>{{ stats.loadError }}</AlertDescription>
          </Alert>

          <div class="flex flex-wrap items-center justify-between gap-x-8 gap-y-2">
            <TotalTime />
            <MeasureSwitch />
          </div>

          <!-- `wide`: the table is at most 1152px wide and the chart is to the right of it. -->
          <div class="grid grid-cols-[minmax(0,1fr)] gap-4 wide:grid-cols-[minmax(0,1fr)_400px] wide:items-start wide:gap-6">
            <PeriodChart class="wide:order-2" @select="onPeriodSelected" />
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
                  :group-label="isHistoryByDay ? row => formatLocalDay(row.playedAt) : undefined"
                  @update:pagination="onHistoryPagination"
                  @update:sorting="onHistorySorting"
                />
              </TabsContent>
              <TabsContent value="files">
                <DataTable
                  :columns="filesColumnsWithBars"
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
          </div>
        </div>
      </TabsContent>
      <TabsContent value="discord" class="mt-4">
        <DiscordTab />
      </TabsContent>
    </Tabs>
  </main>
</template>
