import { errorMessage } from '@/lib/errors'
import { logError } from '@/services/tauri'

// `localStorage` for small choices made in the window. It holds only conveniences, so when it does
// not work, the failure is logged and the app goes on without the stored value.

export function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key)
  }
  catch (error) {
    logError(`Reading "${key}" from localStorage failed: ${errorMessage(error)}`)
    return null
  }
}

export function writeStored(key: string, value: string): void {
  try {
    localStorage.setItem(key, value)
  }
  catch (error) {
    logError(`Writing "${key}" to localStorage failed: ${errorMessage(error)}`)
  }
}
