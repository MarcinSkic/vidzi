import type { FolderTexts } from './folderPresets'
import type { AnilistEntry, DiscordFolder, FolderForm } from '@/types/discord'
import { shallowRef } from 'vue'

/** What is in the form of a folder. Read only once: later changes of the folder must not replace it. */
export function useFolderFields(folder: DiscordFolder) {
  const entry = shallowRef(folder.anilist)
  const texts = shallowRef<FolderTexts>({
    nameRegex: folder.nameRegex,
    line1: folder.line1,
    line2: folder.line2,
  })
  const thumbnailSource = shallowRef(folder.thumbnailSource)

  function edit(change: Partial<FolderTexts>): void {
    texts.value = {
      ...texts.value,
      ...change,
    }
  }

  /** Always the same picture, because it changes nothing in the lines and must not start a new preview. */
  function formToPreview(): FolderForm {
    return { anilist: entry.value, ...texts.value, thumbnailSource: null }
  }

  function formToSave(anilist: AnilistEntry | null): FolderForm {
    return { anilist, ...texts.value, thumbnailSource: thumbnailSource.value }
  }

  return {
    entry,
    texts,
    thumbnailSource,
    edit,
    formToPreview,
    formToSave,
  }
}
