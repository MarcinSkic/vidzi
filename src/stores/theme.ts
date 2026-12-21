import { usePreferredDark } from '@vueuse/core'
import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import { z } from 'zod'
import { errorMessage } from '@/lib/errors'
import { readStored, writeStored } from '@/lib/storage'
import { logError, setWindowTheme } from '@/services/tauri'

const STORAGE_KEY = 'theme'

export const themeChoiceSchema = z.enum(['system', 'light', 'dark'])
export type ThemeChoice = z.infer<typeof themeChoiceSchema>

/**
 * The colours of the window and of its title bar. Kept in `localStorage`, because `settings.json`
 * belongs to the user. Created in `main.ts` before the app is mounted, so the first thing drawn
 * already has the right colours.
 */
export const useThemeStore = defineStore('theme', () => {
  // Nothing stored yet, or something unknown: follow Windows.
  const choice = ref<ThemeChoice>(themeChoiceSchema.catch('system').parse(readStored(STORAGE_KEY)))

  // Choosing light or dark also overrides what WebView2 reports here (see `setWindowTheme`), so
  // this is the theme of Windows only while the choice is `system` — the only time it is used.
  const isSystemDark = usePreferredDark()
  const isDark = computed(() => choice.value === 'system'
    ? isSystemDark.value
    : choice.value === 'dark')

  watch(isDark, (value) => {
    document.documentElement.classList.toggle('dark', value)
  }, { immediate: true })

  watch(choice, async (value) => {
    try {
      await setWindowTheme(value === 'system'
        ? null
        : value)
    }
    catch (error) {
      // Only the title bar keeps the old colour.
      logError(`Setting the window theme failed: ${errorMessage(error)}`)
    }
  }, { immediate: true })

  function choose(next: ThemeChoice): void {
    choice.value = next
    writeStored(STORAGE_KEY, next)
  }

  return { choice, isDark, choose }
})
