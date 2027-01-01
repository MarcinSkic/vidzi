<script setup lang="ts">
import type { FolderPreset, FolderTexts } from './folderPresets'
import type { AnilistEntry, DiscordFolder, FolderForm } from '@/types/discord'
import { computed, onMounted, shallowRef, useId, useTemplateRef } from 'vue'
import { Button } from '@/components/ui/button'
import { isFileInFolder } from '@/lib/paths'
import { useDiscordStore } from '@/stores/discord'
import AnilistForm from './AnilistForm.vue'
import CodeField from './CodeField.vue'
import { createPresetFiller, FOLDER_PRESETS } from './folderPresets'
import FolderPreviewList from './FolderPreviewList.vue'
import { useFolderPreview } from './useFolderPreview'

const props = defineProps<{
  /** Its path can change while the form is open; what is typed in the form stays. */
  folder: DiscordFolder
  save: (form: FolderForm) => Promise<void>
}>()

const emit = defineEmits<{
  close: []
}>()

defineExpose({ focusFirstField })

/** What the lines can use besides the groups of the pattern. */
const FIELDS: { name: string, meaning: string }[] = [
  { name: 'file', meaning: 'file name without the extension' },
  { name: 'title', meaning: 'title written in the file' },
  { name: 'anilist', meaning: 'title of the AniList entry' },
  { name: 'index', meaning: 'number found by the pattern' },
]

// The app has no way of opening the browser, so the address is there to be copied.
const SYNTAX_URL = 'https://docs.rs/minijinja/latest/minijinja/syntax/index.html'

const discord = useDiscordStore()
const id = useId()
const anilistForm = useTemplateRef('anilistForm')
const regexField = useTemplateRef('regexField')

// The rest is read only once: later changes of the folder must not replace what the user types.
const entry = shallowRef(props.folder.anilist)
const texts = shallowRef<FolderTexts>({
  nameRegex: props.folder.nameRegex,
  line1: props.folder.line1,
  line2: props.folder.line2,
})

const {
  previewed,
  groups,
  nameRegexError,
  line1Error,
  line2Error,
  loadError,
  isPreviewing,
} = useFolderPreview(
  () => props.folder.path,
  () => ({ anilist: entry.value, ...texts.value }),
  () => discord.config?.files.filter(file => isFileInFolder(file.path, props.folder.path)) ?? [],
  discord.previewFolder,
)

const hasFieldError = computed(() =>
  nameRegexError.value !== null || line1Error.value !== null || line2Error.value !== null)

const defaultNameRegex = computed(() => discord.config?.defaultNameRegex ?? null)
const applyPreset = createPresetFiller(() => defaultNameRegex.value)

onMounted(focusFirstField)

/** For a dialog, which can take the focus only after it has opened. */
function focusFirstField(): void {
  anilistForm.value?.focusFirstField()
}

function edit(change: Partial<FolderTexts>): void {
  texts.value = {
    ...texts.value,
    ...change,
  }
}

function fillIn(preset: FolderPreset): void {
  texts.value = applyPreset(texts.value, preset)
}

function restoreDefaultRegex(): void {
  if (defaultNameRegex.value === null)
    return
  edit({ nameRegex: defaultNameRegex.value })
  // The clicked button disappears, and the focus would be lost.
  regexField.value?.focus()
}

async function saveWith(anilist: AnilistEntry | null): Promise<void> {
  await props.save({ anilist, ...texts.value })
}
</script>

<template>
  <div role="group" :aria-label="`Discord text for ${folder.path}`" class="rounded-md bg-muted/50 p-3">
    <AnilistForm
      ref="anilistForm"
      v-slot="{ isSaving }"
      :path="folder.path"
      :initial-entry="folder.anilist"
      :save="saveWith"
      :save-without-entry="() => saveWith(null)"
      @entry-change="newEntry => entry = newEntry"
      @close="emit('close')"
    >
      <div role="group" :aria-labelledby="`${id}-presets`" :aria-describedby="`${id}-presets-help`" class="flex flex-col gap-1.5">
        <p :id="`${id}-presets`" class="text-sm font-medium">
          Fill in the fields below for
        </p>
        <div class="flex flex-wrap gap-2">
          <Button
            v-for="preset in FOLDER_PRESETS"
            :key="preset.name"
            type="button"
            variant="outline"
            size="sm"
            :disabled="isSaving"
            @click="fillIn(preset)"
          >
            {{ preset.name }}
          </Button>
        </div>
        <p :id="`${id}-presets-help`" class="text-xs text-muted-foreground">
          "File name" and "Title" show the AniList title instead when the folder or the file has an
          entry. "Opening / Ending" also changes the pattern. Nothing is saved until you press Save.
        </p>
      </div>

      <CodeField
        ref="regexField"
        label="Name pattern (regex)"
        :model-value="texts.nameRegex"
        :error="nameRegexError"
        :readonly="isSaving"
        @update:model-value="nameRegex => edit({ nameRegex })"
      >
        <Button
          v-if="defaultNameRegex !== null && texts.nameRegex !== defaultNameRegex"
          type="button"
          variant="outline"
          aria-label="Default name pattern"
          :disabled="isSaving"
          @click="restoreDefaultRegex"
        >
          Default
        </Button>
        <template #help>
          Takes the file name apart. A plain group in round brackets gives the episode number,
          <code>index</code>; of several, the first that matches. A group with a name, such as
          <code>(?&lt;type&gt;OP|ED)</code>, becomes a field of its own. Can be empty.
        </template>
      </CodeField>

      <CodeField
        label="First line"
        :model-value="texts.line1"
        :error="line1Error"
        :readonly="isSaving"
        :described-by="`${id}-lines-help`"
        @update:model-value="line1 => edit({ line1 })"
      />
      <CodeField
        label="Second line"
        :model-value="texts.line2"
        :error="line2Error"
        :readonly="isSaving"
        :described-by="`${id}-lines-help`"
        @update:model-value="line2 => edit({ line2 })"
      >
        <template #help>
          Leave empty for a single line.
        </template>
      </CodeField>

      <div class="flex flex-col gap-1.5 text-xs text-muted-foreground">
        <p :id="`${id}-fields`">
          Fields for both lines:
        </p>
        <ul :aria-labelledby="`${id}-fields`" class="flex flex-wrap gap-x-4 gap-y-1">
          <li v-for="field in FIELDS" :key="field.name">
            <code class="text-foreground">{{ field.name }}</code> – {{ field.meaning }}
          </li>
          <li v-for="group in groups" :key="group">
            <code class="text-foreground">{{ group }}</code> – from your pattern
          </li>
        </ul>
        <div :id="`${id}-lines-help`" class="flex flex-col gap-1.5">
          <p>
            A line that needs a missing value is not shown, and without the first line nothing is.
            Give an alternative with <code v-pre>{{ anilist or file }}</code>, or leave a gap with
            <code v-pre>{{ number or '' }}</code>. Discord also needs at least 2 characters in a line.
          </p>
          <p>
            You can count with the number: <code v-pre>{{ index - 12 }}</code>. A field from your
            pattern is text and needs <code>|int</code> first: <code v-pre>{{ number|int - 12 }}</code>.
          </p>
        </div>
        <p>
          The whole syntax: <span class="wrap-anywhere select-all">{{ SYNTAX_URL }}</span>
        </p>
      </div>

      <p v-if="loadError !== null" role="alert" class="text-sm wrap-anywhere">
        The files of this folder could not be checked, but you can still save: {{ loadError }}
      </p>
      <!-- Pale while it still belongs to the previous texts. -->
      <FolderPreviewList
        v-else-if="previewed !== null"
        :files="previewed.files"
        :line1="previewed.line1"
        :line2="previewed.line2"
        :class="isPreviewing && 'opacity-60'"
      />
      <p v-else-if="!hasFieldError" class="text-sm text-muted-foreground">
        Checking the files…
      </p>

      <p class="text-xs text-muted-foreground">
        This also applies to subfolders without their own setting.
      </p>
    </AnilistForm>
  </div>
</template>
