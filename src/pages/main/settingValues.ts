// What is typed in the fields of the Settings tab, and back. `undefined` = it cannot be used.

const MAX_PORT = 65535

/** Also with a comma, and with an exponent, which is how very small and large numbers are written back. */
function parseDecimal(text: string): number | undefined {
  const normalised = text.trim().replace(',', '.')
  if (!/^\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(normalised))
    return undefined
  const value = Number(normalised)
  return Number.isFinite(value)
    ? value
    : undefined
}

/** Moves the decimal point in the text. Multiplying would give 7.000000000000001 for 0.07. */
function shiftDecimalPoint(value: number, places: number): number {
  const [digits, exponent = '0'] = String(value).split('e')
  return Number(`${digits}e${Number(exponent) + places}`)
}

/** 0.7 → "70". */
export function formatPercent(share: number): string {
  return String(shiftDecimalPoint(share, 2))
}

/** "70" → 0.7. Above 0 and at most 100 %, as in Rust. */
export function parsePercent(text: string): number | undefined {
  const percent = parseDecimal(text)
  if (percent === undefined)
    return undefined
  const share = shiftDecimalPoint(percent, -2)
  return share > 0 && share <= 1
    ? share
    : undefined
}

export function parseLiveMinutes(text: string): number | undefined {
  const minutes = parseDecimal(text)
  return minutes !== undefined && minutes > 0
    ? minutes
    : undefined
}

export function parsePort(text: string): number | undefined {
  const trimmed = text.trim()
  if (!/^\d{1,5}$/.test(trimmed))
    return undefined
  const port = Number(trimmed)
  return port >= 1 && port <= MAX_PORT
    ? port
    : undefined
}

/**
 * `null` = the default file. "Copy as path" in Explorer puts the path in quotation marks. Whether the path can be used is checked by
 * Rust, which also looks at the disk.
 */
export function parseDbPath(text: string): string | null {
  return text.trim().replace(/^"(.*)"$/, '$1').trim() || null
}

export function formatDbPath(path: string | null): string {
  return path ?? ''
}
