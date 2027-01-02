import { invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, it, vi } from 'vitest'
import { saveSetting } from '../tauri'

vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: vi.fn(),
  invoke: vi.fn(),
}))

beforeEach(() => {
  vi.mocked(invoke).mockReset()
})

it('saveSetting sends an object with one key, as Rust expects', async () => {
  await saveSetting('vlcPort', 9080)
  expect(invoke).toHaveBeenLastCalledWith('save_setting', {
    change: { vlcPort: 9080 },
  })
  await saveSetting('dbPath', null)
  expect(invoke).toHaveBeenLastCalledWith('save_setting', {
    change: { dbPath: null },
  })
})
