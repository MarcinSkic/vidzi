import type { UpdateStatus } from '@/types/update'
import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getUpdateStatus, onUpdateChanged } from '@/services/tauri'
import { useUpdateStore } from '../update'

vi.mock('@/services/tauri', () => ({
  getUpdateStatus: vi.fn(),
  installUpdate: vi.fn(),
  logError: vi.fn(),
  onUpdateChanged: vi.fn(),
}))

const available: UpdateStatus = { kind: 'available', version: '1.3.0', error: null }

describe('useUpdateStore', () => {
  let emit: (status: UpdateStatus) => void

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.mocked(onUpdateChanged).mockImplementation(async (handler) => {
      emit = handler
      return () => {}
    })
  })

  it('shows an update found before the window asked', async () => {
    vi.mocked(getUpdateStatus).mockResolvedValue(available)
    const store = useUpdateStore()
    await store.start()
    expect(store.status).toEqual(available)
  })

  it('keeps an event that came before the answer', async () => {
    vi.mocked(getUpdateStatus).mockImplementation(async () => {
      emit(available)
      return { kind: 'idle' }
    })
    const store = useUpdateStore()
    await store.start()
    expect(store.status).toEqual(available)
  })
})
