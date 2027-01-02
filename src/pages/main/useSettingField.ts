import { computed, ref, shallowRef, watch } from 'vue'

interface SettingFieldOptions<T> {
  /** The saved value. Has to read reactive state. */
  saved: () => T
  format: (value: T) => string
  /** `undefined` = the text cannot be used. */
  parse: (text: string) => T | undefined
  /** Resolves with what went wrong, `null` after a success. */
  save: (value: T) => Promise<string | null>
}

/** The text of a field that saves one setting after Enter or on leaving, not while typing. */
export function useSettingField<T extends string | number | boolean | null>({
  saved,
  format,
  parse,
  save,
}: SettingFieldOptions<T>) {
  const text = ref(format(saved()))
  const isInvalid = computed(() => parse(text.value) === undefined)

  const failure = shallowRef<{ text: string, message: string } | null>(null)
  /** Disappears once the field is edited: it was about the previous text. */
  const saveError = computed(() => failure.value?.text === text.value
    ? failure.value.message
    : null)

  /** What the field is compared with: the last value sent, or the saved one when none is under way. */
  let target = saved()
  let isSaving = false
  /** `target` has changed during a save and has to be sent after it. */
  let isWaiting = false
  /** The saved value has changed during the current save. */
  let hasSavedChanged = false

  /** A text that the user has changed stays. */
  function follow(value: T): void {
    const isUnchanged = text.value === format(target)
    target = value
    if (isUnchanged)
      text.value = format(value)
  }

  // Compares the value: a change of another setting brings a new object, which means nothing here.
  watch(saved, (value) => {
    if (isSaving)
      hasSavedChanged = true
    else
      follow(value)
  })

  async function commit(): Promise<void> {
    // The text first: a number with very many digits would not survive the way there and back.
    if (text.value === format(target))
      return
    const value = parse(text.value)
    if (value === undefined)
      return
    text.value = format(value)
    if (value === target)
      return
    target = value
    isWaiting = true
    if (!isSaving)
      await saveTarget()
  }

  /** One save at a time, so that the last value sent is also the last one saved. */
  async function saveTarget(): Promise<void> {
    isSaving = true
    while (isWaiting) {
      isWaiting = false
      hasSavedChanged = false
      const sentText = format(target)
      const message = await save(target)
      // The result of an older value says nothing about the field any more.
      if (isWaiting)
        continue
      if (message !== null) {
        failure.value = { text: sentText, message }
        target = saved()
      }
      else {
        failure.value = null
        // Otherwise the event is still on its way, and `saved` is the old value. It can differ from
        // what was sent: Rust writes a path in its own way.
        if (hasSavedChanged)
          follow(saved())
      }
    }
    isSaving = false
  }

  /** Enter in a field that has not been edited since the failed save gives no `change` event. */
  async function retry(): Promise<void> {
    if (saveError.value !== null)
      await commit()
  }

  /** As if typed and confirmed. */
  async function enter(newText: string): Promise<void> {
    text.value = newText
    await commit()
  }

  return {
    text,
    isInvalid,
    saveError,
    commit,
    retry,
    enter,
  }
}
