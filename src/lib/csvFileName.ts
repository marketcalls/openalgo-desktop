const IST_DAY = new Intl.DateTimeFormat('en-CA', {
  timeZone: 'Asia/Kolkata',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
})

/**
 * `tradebook_2026-12-23.csv`, by the day in India. The web takes the UTC day,
 * which until 05:30 IST is still yesterday.
 */
export function csvFileName(name: string, at: number = Date.now()): string {
  return `${name}_${IST_DAY.format(at)}.csv`
}
