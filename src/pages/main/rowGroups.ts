/**
 * The heading above each row, or `null` when the row belongs to the same group as the one before.
 * The first row always has one, also when its group started on the previous page.
 */
export function groupHeadings<T>(rows: T[], label: (row: T) => string): (string | null)[] {
  const labels = rows.map(label)
  return labels.map((current, index) => index > 0 && current === labels[index - 1]
    ? null
    : current)
}
