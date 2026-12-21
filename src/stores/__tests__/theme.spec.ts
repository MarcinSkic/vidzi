import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'
import { logError, setWindowTheme } from '@/services/tauri'
import { useThemeStore } from '../theme'

const isSystemDark = ref(false)

vi.mock('@vueuse/core', () => ({
  usePreferredDark: () => isSystemDark,
}))
vi.mock('@/services/tauri', () => ({
  logError: vi.fn(),
  setWindowTheme: vi.fn(),
}))

describe('theme store', () => {
  const stored = new Map<string, string>()
  const toggleClass = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    stored.clear()
    isSystemDark.value = false
    toggleClass.mockReset()
    vi.mocked(setWindowTheme).mockReset().mockResolvedValue()
    vi.mocked(logError).mockReset()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored.get(key) ?? null,
      setItem: (key: string, value: string) => stored.set(key, value),
    })
    vi.stubGlobal('document', {
      documentElement: {
        classList: { toggle: toggleClass },
      },
    })
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it.each([
    [undefined, 'system'],
    ['sepia', 'system'],
    ['system', 'system'],
    ['light', 'light'],
    ['dark', 'dark'],
  ])('stored %s means %s', (value, expected) => {
    if (value !== undefined)
      stored.set('theme', value)
    expect(useThemeStore().choice).toBe(expected)
  })

  it('sets the class and the window theme as soon as it is created', () => {
    stored.set('theme', 'dark')
    useThemeStore()
    expect(toggleClass).toHaveBeenCalledExactlyOnceWith('dark', true)
    expect(setWindowTheme).toHaveBeenCalledExactlyOnceWith('dark')
  })

  it('follows Windows only while the choice is system', async () => {
    const theme = useThemeStore()
    isSystemDark.value = true
    await nextTick()
    expect(theme.isDark).toBe(true)
    expect(toggleClass).toHaveBeenLastCalledWith('dark', true)

    theme.choose('light')
    await nextTick()
    expect(theme.isDark).toBe(false)
    expect(toggleClass).toHaveBeenLastCalledWith('dark', false)
    expect(setWindowTheme).toHaveBeenLastCalledWith('light')
    expect(stored.get('theme')).toBe('light')

    theme.choose('system')
    await nextTick()
    expect(theme.isDark).toBe(true)
    expect(setWindowTheme).toHaveBeenLastCalledWith(null)
    expect(stored.get('theme')).toBe('system')
  })

  it('only logs when the title bar cannot be changed', async () => {
    vi.mocked(setWindowTheme).mockRejectedValue('not allowed')
    const theme = useThemeStore()
    theme.choose('dark')
    await vi.waitFor(() => expect(logError).toHaveBeenCalledWith('Setting the window theme failed: not allowed'))
    expect(theme.isDark).toBe(true)
  })
})
