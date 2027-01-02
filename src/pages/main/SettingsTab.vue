<script setup lang="ts">
import type { LogLevel, ThumbnailSource } from '@/types/settings'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { useSettingsStore } from '@/stores/settings'
import DatabaseField from './DatabaseField.vue'
import SettingChoice from './SettingChoice.vue'
import SettingField from './SettingField.vue'
import SettingSwitch from './SettingSwitch.vue'
import { formatPercent, parseLiveMinutes, parsePercent, parsePort } from './settingValues'
import VlcPasswordField from './VlcPasswordField.vue'

const PICTURES: { value: ThumbnailSource, label: string }[] = [
  { value: 'cover', label: 'AniList cover' },
  { value: 'file', label: 'File thumbnail' },
]

const LOG_LEVELS: { value: LogLevel, label: string }[] = [
  { value: 'off', label: 'Off' },
  { value: 'error', label: 'Errors' },
  { value: 'warn', label: 'Warnings' },
  { value: 'info', label: 'Info' },
  { value: 'debug', label: 'Debug' },
  { value: 'trace', label: 'Trace' },
]

const settings = useSettingsStore()
</script>

<template>
  <div v-if="settings.current" class="flex max-w-3xl flex-col gap-8">
    <p class="text-sm text-muted-foreground">
      Each change is saved by itself: in a field after Enter or when you leave it. It works at once,
      except for another database file. Everything here is kept in <code>settings.json</code>.
    </p>

    <section aria-labelledby="settings-players" class="flex flex-col gap-4">
      <h2 id="settings-players" class="font-semibold">
        Players
      </h2>
      <div class="flex flex-col gap-2">
        <SettingSwitch
          setting="trackVlc"
          label="Track VLC"
          described-by="settings-players-help"
          :value="settings.current.trackVlc"
        />
        <SettingSwitch
          setting="trackMpv"
          label="Track mpv"
          described-by="settings-players-help"
          :value="settings.current.trackMpv"
        />
        <p id="settings-players-help" class="text-sm text-muted-foreground">
          Switching a player off in the middle of a play loses that play if it has not been counted yet.
          One already counted keeps its watched time.
        </p>
      </div>
      <SettingField
        setting="vlcPort"
        label="VLC port"
        class="w-28"
        inputmode="numeric"
        :value="settings.current.vlcPort"
        :format="String"
        :parse="parsePort"
        invalid-text="Type a whole number from 1 to 65535."
      >
        <template #help>
          The same as "HTTP server port" in VLC, which is 8080 there unless you changed it.
        </template>
      </SettingField>
      <VlcPasswordField :password="settings.current.vlcPassword" />
    </section>

    <section aria-labelledby="settings-scrobbling" class="flex flex-col gap-4">
      <h2 id="settings-scrobbling" class="font-semibold">
        Scrobbling
      </h2>
      <SettingField
        setting="percentageRequiredToScrobble"
        label="Count a file after"
        unit="% of its length"
        class="w-28"
        inputmode="decimal"
        :value="settings.current.percentageRequiredToScrobble"
        :format="formatPercent"
        :parse="parsePercent"
        invalid-text="Type a number above 0 and at most 100."
      >
        <template #help>
          Also applies to what is playing now. Plays already saved stay.
        </template>
      </SettingField>
      <SettingField
        setting="liveMinutesRequiredToScrobble"
        label="Count a live broadcast after"
        unit="minutes"
        class="w-28"
        inputmode="decimal"
        :value="settings.current.liveMinutesRequiredToScrobble"
        :format="String"
        :parse="parseLiveMinutes"
        invalid-text="Type a number above 0."
      >
        <template #help>
          A broadcast has no length to take a share of. Vidzi recognises broadcasts only in mpv.
        </template>
      </SettingField>
      <div class="flex flex-col gap-2">
        <SettingSwitch
          setting="saveDate"
          label="Save when a file was played"
          described-by="settings-date-help"
          :value="settings.current.saveDate"
        />
        <p id="settings-date-help" class="text-sm text-muted-foreground">
          Without the date, new plays are not in the chart. The date filters and "Exclude imported" leave
          them out.
        </p>
      </div>
    </section>

    <section aria-labelledby="settings-pictures" class="flex flex-col gap-4">
      <h2 id="settings-pictures" class="font-semibold">
        Pictures
      </h2>
      <SettingChoice
        setting="thumbnailSource"
        label="Pictures in the lists"
        :value="settings.current.thumbnailSource"
        :options="PICTURES"
      >
        <template #help>
          In History, Files and Folders. When a file does not have the chosen picture, the other one is
          shown. A folder on the Discord list can have its own choice.
        </template>
      </SettingChoice>
    </section>

    <section aria-labelledby="settings-advanced" class="flex flex-col gap-4">
      <h2 id="settings-advanced" class="font-semibold">
        Advanced
      </h2>
      <DatabaseField :settings="settings.current" />
      <SettingChoice
        setting="logLevel"
        label="Log level"
        :value="settings.current.logLevel"
        :options="LOG_LEVELS"
      >
        <template #help>
          How much Vidzi writes to its log files. Each level also has everything from the ones before it.
        </template>
      </SettingChoice>
    </section>
  </div>
  <Alert v-else-if="settings.loadError" variant="destructive">
    <AlertDescription>{{ settings.loadError }}</AlertDescription>
  </Alert>
  <p v-else class="py-6 text-center text-sm text-muted-foreground">
    Loading…
  </p>
</template>
