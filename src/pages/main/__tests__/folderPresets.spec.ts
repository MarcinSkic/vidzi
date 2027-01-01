import { describe, expect, it } from 'vitest'
import { createPresetFiller, FOLDER_PRESETS } from '../folderPresets'

const DEFAULT_REGEX = 'E(\\d+)'
const OPENING_REGEX = '^(?:\\d{4}\\.? )?(?<name>.+?)(?: EP(?<episode>\\d+))?(?: ?(?<type>OPED|OP|ED|IN)(?<number>\\d*))?$'

const texts = { nameRegex: 'mine (\\d+)', line1: 'old', line2: 'old' }

function openForm() {
  return createPresetFiller(() => DEFAULT_REGEX)
}

function preset(name: string) {
  return FOLDER_PRESETS.find(preset => preset.name === name)!
}

const opening = preset('Opening / Ending')

describe('folder presets', () => {
  it.each([
    ['File name', '{{ anilist or file }}', ''],
    ['Title', '{{ anilist or title }}', ''],
    ['AniList + episode', '{{ anilist }}', 'Episode {{ index }}'],
    ['AniList or nothing', '{{ anilist }}', ''],
  ])('"%s" fills in both lines and keeps the pattern', (name, line1, line2) => {
    expect(openForm()(texts, preset(name))).toEqual({ nameRegex: texts.nameRegex, line1, line2 })
  })

  it('"Opening / Ending" also changes the pattern', () => {
    expect(openForm()(texts, opening)).toEqual({
      nameRegex: OPENING_REGEX,
      line1: '{{ anilist or name }}',
      line2: `{% if episode %}Episode {{ episode }} {% endif %}{{ {'OP': 'Opening', 'ED': 'Ending', 'IN': 'Insert', 'OPED': 'Opening / Ending'}[type] }} {{ number or '' }}`,
    })
  })

  // The syntax used here means the same in JavaScript as in Rust.
  it.each([
    [
      '0160. Oshi No Ko S2 OP2',
      'Oshi No Ko S2',
      undefined,
      'OP',
      '2',
    ],
    [
      '0161 Oshi No Ko ED',
      'Oshi No Ko',
      undefined,
      'ED',
      '',
    ],
    [
      'Show S1ED',
      'Show S1',
      undefined,
      'ED',
      '',
    ],
    [
      '0458. Show S2 EP13 ED1',
      'Show S2',
      '13',
      'ED',
      '1',
    ],
    ['Show EP0 ED', 'Show', '0', 'ED', ''],
    [
      'Show IN1',
      'Show',
      undefined,
      'IN',
      '1',
    ],
    [
      'Show OPED1',
      'Show',
      undefined,
      'OPED',
      '1',
    ],
    [
      '0017. Show Dance',
      'Show Dance',
      undefined,
      undefined,
      undefined,
    ],
  ])('the pattern of "Opening / Ending" fits "%s"', (file, name, episode, type, number) => {
    expect(new RegExp(OPENING_REGEX).exec(file)?.groups).toEqual({ name, episode, type, number })
  })

  const others = FOLDER_PRESETS.filter(other => other !== opening)

  it.each(others)('"$name" puts back the pattern replaced by "Opening / Ending"', (other) => {
    const fillIn = openForm()
    // A second click must not take its own pattern for the earlier one.
    const filled = fillIn(fillIn(texts, opening), opening)
    expect(fillIn(filled, other).nameRegex).toBe(texts.nameRegex)
  })

  it.each(others)('"$name" leaves a pattern typed after "Opening / Ending"', (other) => {
    const fillIn = openForm()
    const filled = fillIn(texts, opening)
    expect(fillIn({ ...filled, nameRegex: 'typed' }, other).nameRegex).toBe('typed')
  })

  it('puts back an empty pattern too', () => {
    const fillIn = openForm()
    const filled = fillIn({ ...texts, nameRegex: '' }, opening)
    expect(fillIn(filled, preset('Title')).nameRegex).toBe('')
  })

  it('puts back the default pattern when the form was opened with the one of "Opening / Ending"', () => {
    const saved = { ...texts, nameRegex: OPENING_REGEX }
    expect(openForm()(saved, preset('AniList + episode')).nameRegex).toBe(DEFAULT_REGEX)
  })
})
