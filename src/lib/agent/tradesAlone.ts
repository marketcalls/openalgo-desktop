// What an automation that trades on its own can do at most, for the dialog
// that asks the trader before it may.

import type { AgentSettings } from '@/api/agent'
import type { SchedulePreview } from '@/api/agentRoutines'

/** The most order calls one run makes on its own. */
export const ORDER_CALLS = 10
/** How late a scheduled run may start and still trade on its own. */
export const ON_TIME_MINUTES = 5
/** How long after its time a run may place orders on its own. */
export const LASTS_MINUTES = 15

/** Characters nobody sees, or that turn text around; the joiners of Indian scripts are neither. */
const UNSEEN = /(?![\u200c\u200d])[\p{Cf}\p{Cc}\p{Co}]/gu
const LAYOUT = new Set(['\n', '\t'])

/** A text as it is stored: a character that cannot be seen stands there as its number. */
export function withUnseen(text: string): string {
  return text.replace(UNSEEN, (char) => {
    if (LAYOUT.has(char)) return char
    const number = (char.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0')
    return `[U+${number}]`
  })
}

/** The most order calls it makes by itself, in a run and in a day. */
export function mostLine(preview: SchedulePreview, aiRunsPerDay: number): string {
  if (preview.schedule.kind === 'once') {
    return `It runs once and makes up to ${ORDER_CALLS} order calls by itself.`
  }
  const runs = Math.min(preview.runs_per_day, aiRunsPerDay)
  const inADay = `up to ${ORDER_CALLS * runs} order calls in a day`
  return `Up to ${ORDER_CALLS} order calls in a run and up to ${runs} ${runs === 1 ? 'run' : 'runs'} a day: ${inADay}.`
}

/** What the limit for one chat is worth here, where every run has a chat of its own. */
export function chatLimitLine({ max_orders_per_session: orders }: AgentSettings): string {
  if (orders === 0) {
    return 'Your limit for one chat is 0 orders, so no order goes out until you raise it.'
  }
  return `Your limit of ${orders} ${orders === 1 ? 'order' : 'orders'} in one chat starts again with each run. No limit adds up the orders, or the loss, of a day.`
}

/** What one call may sweep, and whether the trader's setting lets it. */
export function bulkLine({ allow_bulk_destructive: allowed }: AgentSettings): string {
  return allowed
    ? 'Cancelling every open order is one call, and so is closing every position. Your Agent settings allow both.'
    : 'Cancelling every open order would be one call, and so would closing every position. Both are off in your Agent settings, so it can do neither.'
}
