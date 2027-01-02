import type { EffectScope } from 'vue'
import type { Filters } from '@/types/query'
import { CalendarDate } from '@internationalized/date'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { endOfLocalDayUtc, startOfLocalDayUtc } from '@/lib/filters'
import { TYPING_PAUSE_MS, useFiltersForm } from '../useFiltersForm'

const NO_FILTERS: Filters = {
  fileRegex: null,
  fromDate: null,
  toDate: null,
  excludeImported: false,
}

describe('useFiltersForm', () => {
  const apply = vi.fn<(filters: Filters) => Promise<void>>()
  let scope: EffectScope

  function createForm() {
    return scope.run(() => useFiltersForm(apply))!
  }

  function type(form: ReturnType<typeof createForm>, regex: string): void {
    form.fileRegex.value = regex
    form.applyAfterTyping()
  }

  beforeEach(() => {
    vi.useFakeTimers()
    apply.mockReset()
    scope = effectScope()
  })

  afterEach(() => {
    scope.stop()
    vi.useRealTimers()
  })

  it('applies a regex once, after a pause in typing', () => {
    const form = createForm()
    type(form, 'e')
    vi.advanceTimersByTime(TYPING_PAUSE_MS - 1)
    type(form, 'ep')
    vi.advanceTimersByTime(TYPING_PAUSE_MS - 1)
    expect(apply).not.toHaveBeenCalled()

    vi.advanceTimersByTime(1)
    expect(apply).toHaveBeenCalledExactlyOnceWith({ ...NO_FILTERS, fileRegex: 'ep' })
  })

  it('applies at once on Enter or another field, without a second time after the pause', () => {
    const form = createForm()
    type(form, 'ep')
    form.excludeImported.value = true
    form.applyNow()
    vi.advanceTimersByTime(TYPING_PAUSE_MS)
    expect(apply).toHaveBeenCalledExactlyOnceWith({ ...NO_FILTERS, fileRegex: 'ep', excludeImported: true })
  })

  it('reset clears every field, applies once and cancels the typed regex', () => {
    const form = createForm()
    form.fromDay.value = new CalendarDate(2026, 12, 1)
    form.toDay.value = new CalendarDate(2026, 12, 2)
    form.excludeImported.value = true
    type(form, 'ep')
    form.reset()
    vi.advanceTimersByTime(TYPING_PAUSE_MS)
    expect(apply).toHaveBeenCalledExactlyOnceWith(NO_FILTERS)
  })

  it('setDays sets both days, keeps the other fields and applies once', () => {
    const form = createForm()
    form.excludeImported.value = true
    type(form, 'ep')
    const from = new CalendarDate(2026, 12, 1)
    const to = new CalendarDate(2026, 12, 31)
    form.setDays(from, to)
    vi.advanceTimersByTime(TYPING_PAUSE_MS)
    expect(form.fromDay.value).toBe(from)
    expect(form.toDay.value).toBe(to)
    expect(apply).toHaveBeenCalledExactlyOnceWith({
      fileRegex: 'ep',
      fromDate: startOfLocalDayUtc(from),
      toDate: endOfLocalDayUtc(to),
      excludeImported: true,
    })

    form.setDays(undefined, undefined)
    expect(apply).toHaveBeenLastCalledWith({ ...NO_FILTERS, fileRegex: 'ep', excludeImported: true })
  })

  it('shows one file at once, instead of a regex still being typed, and keeps the other fields', async () => {
    const form = createForm()
    const from = new CalendarDate(2026, 12, 1)
    form.fromDay.value = from
    form.excludeImported.value = true
    type(form, 'ep')
    await form.setFileName(' [A] ep.1.mkv ')
    vi.advanceTimersByTime(TYPING_PAUSE_MS)
    expect(form.fileRegex.value).toBe(String.raw`^ \[A\] ep\.1\.mkv $`)
    expect(apply).toHaveBeenCalledExactlyOnceWith({
      fileRegex: String.raw`^ \[A\] ep\.1\.mkv $`,
      fromDate: startOfLocalDayUtc(from),
      toDate: null,
      excludeImported: true,
    })
  })

  it('applies nothing after the form is gone', () => {
    type(createForm(), 'ep')
    scope.stop()
    vi.advanceTimersByTime(TYPING_PAUSE_MS)
    expect(apply).not.toHaveBeenCalled()
  })
})
