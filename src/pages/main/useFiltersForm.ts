import type { DateValue } from '@internationalized/date'
import type { Filters } from '@/types/query'
import { useTimeoutFn } from '@vueuse/core'
import { shallowRef } from 'vue'
import { escapeForRegex, toFilters } from '@/lib/filters'

/** A typed regex is applied after a pause this long. */
export const TYPING_PAUSE_MS = 400

/**
 * The values of the filter form and when they are applied. The form calls `applyNow` from its
 * events; watchers would apply once per cleared field on `reset`.
 */
export function useFiltersForm(apply: (filters: Filters) => Promise<void>) {
  const fileRegex = shallowRef('')
  const fromDay = shallowRef<DateValue | undefined>()
  const toDay = shallowRef<DateValue | undefined>()
  const excludeImported = shallowRef(false)

  // Stops by itself when the component is unmounted.
  const typingPause = useTimeoutFn(applyNow, TYPING_PAUSE_MS, { immediate: false })

  /** Applies all fields, also a regex still being typed, so its timer has nothing left to do. */
  async function applyNow(): Promise<void> {
    typingPause.stop()
    await apply(toFilters({
      fileRegex: fileRegex.value,
      fromDay: fromDay.value,
      toDay: toDay.value,
      excludeImported: excludeImported.value,
    }))
  }

  function applyAfterTyping(): void {
    typingPause.start()
  }

  /** Sets both days and applies once; `undefined` = no limit. Resolves when that has ended. */
  async function setDays(from: DateValue | undefined, to: DateValue | undefined): Promise<void> {
    fromDay.value = from
    toDay.value = to
    await applyNow()
  }

  /** Only the plays of this file; the other fields stay. Resolves when that has ended. */
  async function setFileName(fileName: string): Promise<void> {
    fileRegex.value = `^${escapeForRegex(fileName)}$`
    await applyNow()
  }

  function reset(): void {
    fileRegex.value = ''
    fromDay.value = undefined
    toDay.value = undefined
    excludeImported.value = false
    void applyNow()
  }

  return {
    fileRegex,
    fromDay,
    toDay,
    excludeImported,
    applyNow,
    applyAfterTyping,
    setDays,
    setFileName,
    reset,
  }
}
