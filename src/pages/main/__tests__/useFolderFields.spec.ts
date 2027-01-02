import type { DiscordFolder } from '@/types/discord'
import { describe, expect, it } from 'vitest'
import { useFolderFields } from '../useFolderFields'

const entry = { id: 1, title: 'Show', coverUrl: null }
const folder: DiscordFolder = {
  path: 'F:\\Anime',
  anilist: entry,
  nameRegex: 'E(\\d+)',
  line1: '{{ file }}',
  line2: '',
  thumbnailSource: 'file',
}

describe('useFolderFields', () => {
  it('sends back everything it was opened with', () => {
    const { path, ...form } = folder
    expect(useFolderFields(folder).formToSave(entry)).toEqual(form)
  })

  it.each(['cover', null] as const)('sends the changed choice of pictures: %s', (choice) => {
    const fields = useFolderFields(folder)
    fields.thumbnailSource.value = choice
    fields.edit({ line1: 'a' })
    expect(fields.formToSave(null)).toEqual({
      anilist: null,
      nameRegex: 'E(\\d+)',
      line1: 'a',
      line2: '',
      thumbnailSource: choice,
    })
  })

  it('does not change the preview with the choice of pictures', () => {
    const fields = useFolderFields(folder)
    const before = fields.formToPreview()
    fields.thumbnailSource.value = 'cover'
    expect(fields.formToPreview()).toEqual(before)
  })
})
