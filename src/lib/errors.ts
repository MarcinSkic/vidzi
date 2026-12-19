/** A readable message from whatever a failed call threw — Tauri commands reject with a string. */
export function errorMessage(error: unknown): string {
  if (typeof error === 'string')
    return error
  if (error instanceof Error)
    return error.message
  return String(error)
}
