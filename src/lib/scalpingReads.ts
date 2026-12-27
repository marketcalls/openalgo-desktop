/**
 * Desktop: the scalping page's lists while they have not been read. Such a list
 * is not known. It is never shown as an empty one, which would say that the
 * trader holds nothing.
 */
import type { UseQueryResult } from '@tanstack/react-query'

type Read = Pick<UseQueryResult, 'data' | 'isLoading' | 'errorUpdateCount'>

/**
 * What the page says in place of `what` while one of the `reads` it is made of
 * has no answer, or null once all have one. A read that failed stays told as
 * such while it is tried again, so `next`, what the trader can do, does not
 * come and go.
 */
export function notRead(what: string, reads: Read[], next: string): string | null {
  const missing = reads.filter((read) => read.data === undefined)
  if (missing.length === 0) return null
  const isFirstTry = missing.every((read) => read.isLoading && read.errorUpdateCount === 0)
  if (isFirstTry) return `Reading your ${what}`
  return `Your ${what} could not be read, so none are shown. ${next}`
}
