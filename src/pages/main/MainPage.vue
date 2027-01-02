<script setup lang="ts">
import type { PaginationState, SortingState } from '@tanstack/vue-table'
import type { SelectedRow } from './scrobbleSelection'
import type { DayRange } from '@/lib/periods'
import type { GroupedByFile } from '@/types/scrobbles'
import { FolderOpen, ScrollText } from '@lucide/vue'
import { computed, nextTick, onMounted, ref, useTemplateRef } from 'vue'
import { toast } from 'vue-sonner'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { errorMessage } from '@/lib/errors'
import { formatLocalDay } from '@/lib/time'
import { getAppName, logError, openDataDir, openLogDir } from '@/services/tauri'
import { useDiscordStore } from '@/stores/discord'
import { useSettingsStore } from '@/stores/settings'
import { useStatsStore } from '@/stores/stats'
import { useStatusStore } from '@/stores/status'
import { useThumbnailsStore } from '@/stores/thumbnails'
import { useUpdateStore } from '@/stores/update'
import AddFolderDialog from './AddFolderDialog.vue'
import { createFilesColumns, historyColumns } from './columns'
import CsvImportButton from './CsvImportButton.vue'
import DataTable from './DataTable.vue'
import { daySummary } from './daySummary'
import DeleteScrobblesDialog from './DeleteScrobblesDialog.vue'
import DiscordTab from './DiscordTab.vue'
import EditMenuItems from './EditMenuItems.vue'
import EditScrobblesDialog from './EditScrobblesDialog.vue'
import FileAnilistDialog from './FileAnilistDialog.vue'
import FiltersForm from './FiltersForm.vue'
import FoldersTab from './FoldersTab.vue'
import MeasureSwitch from './MeasureSwitch.vue'
import PeriodChart from './PeriodChart.vue'
import ScrobbleMenu from './ScrobbleMenu.vue'
import SettingsTab from './SettingsTab.vue'
import StatusCard from './StatusCard.vue'
import ThemeSwitch from './ThemeSwitch.vue'
import ThumbnailPopup from './ThumbnailPopup.vue'
import TotalTime from './TotalTime.vue'
import UpdateAlert from './UpdateAlert.vue'

const statusStore = useStatusStore()
const stats = useStatsStore()
const updateStore = useUpdateStore()
const discordStore = useDiscordStore()
const settingsStore = useSettingsStore()
const thumbnailsStore = useThumbnailsStore()

const appName = ref('Vidzi')
const filtersForm = useTemplateRef('filtersForm')
const mainTabs = useTemplateRef('mainTabs')
const fileAnilistDialog = useTemplateRef('fileAnilistDialog')
const addFolderDialog = useTemplateRef('addFolderDialog')
const editDialog = useTemplateRef('editDialog')
const deleteDialog = useTemplateRef('deleteDialog')

/** The selected list: History, Files or Folders. */
const listTab = ref<string | number>('history')
const filesColumns = createFilesColumns(fileName => void showInHistory(fileName))
const filesColumnsWithBars = computed(() => filesColumns(stats.measure, stats.files.items))
// Sorted by anything else, the days would be mixed.
const isHistoryByDay = computed(() => stats.historySorting[0]?.id === 'playedAt')

onMounted(() => {
  void loadAppName()
  void statusStore.start()
  void stats.start()
  void updateStore.start()
  void discordStore.start()
  void settingsStore.start()
  void thumbnailsStore.start()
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

/** `opener` is the button that gets the focus back; the item of a menu is gone by then. */
let dialogOpener: HTMLElement | null = null

function editAnilist(path: string, opener: HTMLElement | null = null): void {
  dialogOpener = opener
  fileAnilistDialog.value?.open(path)
}

function addFolder(folders: string[], opener: HTMLElement | null = null): void {
  dialogOpener = opener
  addFolderDialog.value?.open(folders)
}

function editRow(row: SelectedRow): void {
  dialogOpener = null
  void editDialog.value?.open(row)
}

function deleteRow(row: SelectedRow): void {
  dialogOpener = null
  void deleteDialog.value?.open(row)
}

/** With the filters that its number of plays was counted with. */
function fileRow(file: GroupedByFile): SelectedRow {
  return { kind: 'file', fileName: file.fileName, filters: stats.filters }
}

/**
 * The inner one if there is one. It is always there, and focusing any other tab would switch to it.
 */
function selectedTab(): HTMLElement | undefined {
  const selectedTabs: HTMLElement[] = [
    ...mainTabs.value?.$el.querySelectorAll('[role=tab][data-state=active]') ?? [],
  ]
  return selectedTabs.filter(tab => tab.checkVisibility()).at(-1)
}

/**
 * To the button that opened the dialog, unless it is gone or the player has gone on to a file without
 * a possible entry. Otherwise to the selected tab.
 */
function returnFocus(): void {
  const isOpenerUsable = dialogOpener?.isConnected && dialogOpener.getAttribute('aria-disabled') !== 'true'
  const target = isOpenerUsable
    ? dialogOpener
    : selectedTab()
  target?.focus({ preventScroll: true })
}

/** The days go through the form, so its fields always show the range of the chart. */
async function onPeriodSelected(days: DayRange | null): Promise<void> {
  await filtersForm.value?.setDays(days?.from, days?.to)
  // Nothing was loaded, and the message under the field can be off screen.
  if (stats.fileRegexError !== null)
    toast.error('Fix the path or file name regex first; until then the chart cannot change.')
}

/** The plays of one file, from its name in Files. */
async function showInHistory(fileName: string): Promise<void> {
  await filtersForm.value?.setFileName(fileName)
  // Nothing was loaded, so History would show the plays of other files. The error is already shown.
  if (stats.loadError !== null)
    return
  listTab.value = 'history'
  await nextTick()
  // The clicked name is gone. With scrolling: it could be far below the beginning of History.
  selectedTab()?.focus()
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

    <StatusCard @edit-anilist="editAnilist" @add-folder="addFolder" />

    <!-- Hidden, not unmounted: the filters, sorting, pages and texts not saved yet stay when the user comes back. -->
    <Tabs ref="mainTabs" default-value="statistics" :unmount-on-hide="false">
      <TabsList>
        <TabsTrigger value="statistics">
          Statistics
        </TabsTrigger>
        <TabsTrigger value="discord">
          Discord
        </TabsTrigger>
        <TabsTrigger value="settings">
          Settings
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
            <Tabs v-model="listTab">
              <TabsList>
                <TabsTrigger value="history">
                  History
                </TabsTrigger>
                <TabsTrigger value="files">
                  Files
                </TabsTrigger>
                <TabsTrigger value="folders">
                  Folders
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
                  :group-summary="row => daySummary(row, stats.history.days)"
                  :row-key="row => row.id"
                  @update:pagination="onHistoryPagination"
                  @update:sorting="onHistorySorting"
                >
                  <template #rowMenu="{ row }">
                    <ScrobbleMenu
                      :scrobble="row"
                      @edit-anilist="editAnilist"
                      @add-folder="addFolder"
                      @edit="editRow({ kind: 'scrobble', scrobble: row })"
                      @delete="deleteRow({ kind: 'scrobble', scrobble: row })"
                    />
                  </template>
                </DataTable>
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
                  :row-key="row => row.fileName"
                  @update:pagination="onFilesPagination"
                  @update:sorting="onFilesSorting"
                >
                  <template #rowMenu="{ row }">
                    <EditMenuItems @edit="editRow(fileRow(row))" @delete="deleteRow(fileRow(row))" />
                  </template>
                </DataTable>
              </TabsContent>
              <TabsContent value="folders">
                <FoldersTab />
              </TabsContent>
            </Tabs>
          </div>
        </div>
      </TabsContent>
      <TabsContent value="discord" class="mt-4">
        <DiscordTab />
      </TabsContent>
      <TabsContent value="settings" class="mt-4">
        <SettingsTab />
      </TabsContent>
    </Tabs>

    <ThumbnailPopup />
    <FileAnilistDialog ref="fileAnilistDialog" @return-focus="returnFocus" />
    <AddFolderDialog ref="addFolderDialog" @return-focus="returnFocus" />
    <EditScrobblesDialog ref="editDialog" @return-focus="returnFocus" />
    <DeleteScrobblesDialog ref="deleteDialog" @return-focus="returnFocus" />
  </main>
</template>
