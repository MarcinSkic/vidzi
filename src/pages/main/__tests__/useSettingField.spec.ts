import { beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'
import { formatPercent, parsePercent, parsePort } from '../settingValues'
import { useSettingField } from '../useSettingField'

describe('useSettingField', () => {
  const settings = ref({ vlcPort: 9080, trackVlc: true })
  const save = vi.fn<(port: number) => Promise<string | null>>()

  function open() {
    return useSettingField({
      saved: () => settings.value.vlcPort,
      format: String,
      parse: parsePort,
      save,
    })
  }

  beforeEach(() => {
    settings.value = { vlcPort: 9080, trackVlc: true }
    save.mockReset().mockResolvedValue(null)
  })

  it('saves what was typed only when asked to', async () => {
    const field = open()
    field.text.value = ' 8080 '
    await nextTick()
    expect(save).not.toHaveBeenCalled()
    await field.commit()
    expect(save).toHaveBeenCalledExactlyOnceWith(8080)
    expect(field.text.value).toBe('8080')
  })

  it('does not save a text that cannot be used', async () => {
    const field = open()
    field.text.value = '99999'
    expect(field.isInvalid.value).toBe(true)
    await field.commit()
    expect(save).not.toHaveBeenCalled()
    expect(field.text.value).toBe('99999')
  })

  it('does not save the same value again', async () => {
    const field = open()
    await field.commit()
    field.text.value = '09080'
    await field.commit()
    expect(save).not.toHaveBeenCalled()
    expect(field.text.value).toBe('9080')
  })

  it('leaves an untouched value with more digits than the field can give back', async () => {
    const share = 0.12345678901234568
    const saveShare = vi.fn<(share: number) => Promise<string | null>>()
    const field = useSettingField({
      saved: () => share,
      format: formatPercent,
      parse: parsePercent,
      save: saveShare,
    })
    await field.commit()
    expect(saveShare).not.toHaveBeenCalled()
  })

  /** The event from Rust. */
  async function arrive(vlcPort: number): Promise<void> {
    settings.value = { vlcPort, trackVlc: false }
    await nextTick()
  }

  /** Saves that end only when told to. */
  function delaySaves() {
    const finish: ((message: string | null) => void)[] = []
    save.mockImplementation(() => new Promise((resolve) => {
      finish.push(resolve)
    }))
    return async (index: number, message: string | null = null) => {
      finish[index]!(message)
      await vi.waitFor(() => {})
      await nextTick()
    }
  }

  it('follows the saved value, but not over what is being typed', async () => {
    const field = open()
    await arrive(7000)
    expect(field.text.value).toBe('7000')
    field.text.value = '80'
    await arrive(7000)
    await arrive(6000)
    expect(field.text.value).toBe('80')
  })

  it.each(['before', 'after'])('keeps what was typed during its own slow save, event %s its end', async (order) => {
    const finish = delaySaves()
    const field = open()
    field.text.value = '8080'
    void field.commit()
    field.text.value = '80'
    if (order === 'before')
      await arrive(8080)
    await finish(0)
    if (order === 'after')
      await arrive(8080)
    expect(field.text.value).toBe('80')
    void field.commit()
    expect(save).toHaveBeenLastCalledWith(80)
  })

  it('saves the old value again when the user returns to it during a save, one save at a time', async () => {
    const finish = delaySaves()
    const field = open()
    field.text.value = '8080'
    void field.commit()
    field.text.value = '9080'
    void field.commit()
    expect(save).toHaveBeenCalledExactlyOnceWith(8080)
    await arrive(8080)
    expect(field.text.value).toBe('9080')
    await finish(0)
    expect(save).toHaveBeenCalledTimes(2)
    expect(save).toHaveBeenLastCalledWith(9080)
    await arrive(9080)
    await finish(1)
    expect(field.text.value).toBe('9080')
  })

  it('sends only the newest of the values entered during a save', async () => {
    const finish = delaySaves()
    const field = open()
    for (const port of ['1', '2', '3']) {
      field.text.value = port
      void field.commit()
    }
    await finish(0, 'locked')
    expect(save.mock.calls).toEqual([
      [1],
      [3],
    ])
    expect(field.saveError.value).toBeNull()
    await finish(1)
    await arrive(3)
    expect(field.text.value).toBe('3')
  })

  it('shows the value as Rust has saved it', async () => {
    const finish = delaySaves()
    const field = open()
    field.text.value = '8080'
    void field.commit()
    await arrive(8081)
    await finish(0)
    expect(field.text.value).toBe('8081')
  })

  it('keeps the text after a failed save and says what went wrong until it is edited', async () => {
    save.mockResolvedValue('locked')
    const field = open()
    field.text.value = '8080'
    await field.commit()
    expect(field.text.value).toBe('8080')
    expect(field.saveError.value).toBe('locked')
    field.text.value = '8081'
    expect(field.saveError.value).toBeNull()
  })

  it('tries again only after a failed save', async () => {
    const field = open()
    field.text.value = '8080'
    await field.retry()
    expect(save).not.toHaveBeenCalled()
    save.mockResolvedValueOnce('locked')
    await field.commit()
    await field.retry()
    expect(save).toHaveBeenCalledTimes(2)
    expect(field.saveError.value).toBeNull()
  })
})
