import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, expect, it, vi } from 'vitest'
import { toast } from 'vue-sonner'
import { logError, saveSetting } from '@/services/tauri'
import { useSaveSetting } from '../useSaveSetting'

vi.mock('vue-sonner', () => ({
  toast: {
    error: vi.fn(),
  },
}))
vi.mock('@/services/tauri', () => ({
  getSettings: vi.fn(),
  logError: vi.fn(),
  onSettingsChanged: vi.fn(),
  saveSetting: vi.fn(),
}))

beforeEach(() => {
  vi.resetAllMocks()
  setActivePinia(createPinia())
})

it('says nothing after a success', async () => {
  expect(await useSaveSetting()('trackVlc', false)).toBeNull()
  expect(saveSetting).toHaveBeenCalledExactlyOnceWith('trackVlc', false)
  expect(toast.error).not.toHaveBeenCalled()
})

it('shows the message of a failed save, but keeps it out of the log', async () => {
  const message = 'D:\\Private\\settings.json is not valid'
  vi.mocked(saveSetting).mockRejectedValue(message)
  expect(await useSaveSetting()('vlcPassword', 'secret')).toBe(message)
  expect(toast.error).toHaveBeenCalledExactlyOnceWith(`Could not save the VLC password: ${message}`)
  const logged = vi.mocked(logError).mock.calls.flat().join()
  expect(logged).toContain('vlcPassword')
  expect(logged).not.toMatch(/Private|secret/)
})
