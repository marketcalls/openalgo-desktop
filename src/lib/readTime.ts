import { MISSING } from '@/lib/classes'

const IST = 'Asia/Kolkata'

const CLOCK = new Intl.DateTimeFormat('en-IN', {
  timeZone: IST,
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: true,
})

const DATE = new Intl.DateTimeFormat('en-IN', { timeZone: IST, day: 'numeric', month: 'short' })

/** The IST calendar day, to tell today from another day. */
const DAY = new Intl.DateTimeFormat('en-CA', {
  timeZone: IST,
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
})

/**
 * A time the page read or failed to read something, or a gap began, in
 * IST; with the date when it is not today, so a gap open since yesterday
 * does not read as one from this afternoon.
 */
export function readTime(ms: number | null, now: number = Date.now()): string {
  if (ms === null) return MISSING
  const at = new Date(ms)
  const date = DAY.format(at) === DAY.format(new Date(now)) ? '' : `${DATE.format(at)}, `
  return `${date}${CLOCK.format(at)} IST`
}
