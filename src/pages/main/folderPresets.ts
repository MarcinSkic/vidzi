import type { FolderForm } from '@/types/discord'

/** A ready set of templates that fills in the form of a folder. */
export interface FolderPreset {
  name: string
  line1: string
  line2: string
  /** Only when the lines need fields that the current pattern may not have. */
  nameRegex?: string
}

/**
 * `0160. Show S2 OP2`: the season stays in the name. A file without a type has only the name.
 * `Show EP3 ED`: a song of one episode. Not the group `index`, because episode 0 would count as none.
 */
const OPENING_REGEX = String.raw`^(?:\d{4}\.? )?(?<name>.+?)(?: EP(?<episode>\d+))?(?: ?(?<type>OPED|OP|ED|IN)(?<number>\d*))?$`

export const FOLDER_PRESETS: FolderPreset[] = [
  { name: 'File name', line1: '{{ anilist or file }}', line2: '' },
  { name: 'Title', line1: '{{ anilist or title }}', line2: '' },
  { name: 'AniList + episode', line1: '{{ anilist }}', line2: 'Episode {{ index }}' },
  { name: 'AniList or nothing', line1: '{{ anilist }}', line2: '' },
  {
    name: 'Opening / Ending',
    line1: '{{ anilist or name }}',
    line2: '{% if episode %}Episode {{ episode }} {% endif %}{{ {\'OP\': \'Opening\', \'ED\': \'Ending\', \'IN\': \'Insert\', \'OPED\': \'Opening / Ending\'}[type] }} {{ number or \'\' }}',
    nameRegex: OPENING_REGEX,
  },
]

export type FolderTexts = Pick<FolderForm, 'nameRegex' | 'line1' | 'line2'>

/**
 * Fills in the fields of one open form. It remembers the pattern that a preset has replaced, so that
 * another preset can put it back; a pattern typed by the user stays. `defaultRegex` is for a form
 * opened with the pattern of the preset, where the earlier one is not known.
 */
export function createPresetFiller(defaultRegex: () => string | null) {
  let replacedRegex: string | null = null

  return function fillIn(texts: FolderTexts, { line1, line2, nameRegex }: FolderPreset): FolderTexts {
    if (nameRegex !== undefined) {
      if (texts.nameRegex !== nameRegex)
        replacedRegex = texts.nameRegex
      return { line1, line2, nameRegex }
    }
    return {
      line1,
      line2,
      nameRegex: texts.nameRegex === OPENING_REGEX
        ? replacedRegex ?? defaultRegex() ?? texts.nameRegex
        : texts.nameRegex,
    }
  }
}
