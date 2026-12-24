import { AlertTriangle } from 'lucide-react'
import { Notice } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import type { StaleBook } from '@/hooks/useBookRead'
import { RULE } from '@/lib/classes'
import type { ReadState } from '@/lib/readState'
import { readTime } from '@/lib/readTime'
import { cn } from '@/lib/utils'

/**
 * A band over a part of a page whose latest read failed: that it is not known,
 * or from when the figures still shown are. Not a live region, since a part
 * that is polled would be announced on every failure.
 */
export function ReadNote({
  what,
  read,
  onRetry,
}: {
  /** The part, as a plural that starts the sentence: "Ban lists and settings". */
  what: string
  read: ReadState & { stale: StaleBook | null }
  onRetry: () => void
}) {
  const { error, stale } = read
  if (!error && !stale) return null
  return (
    <div className={cn('bg-surface border-b border-line px-3 py-3 xl:px-4', RULE)}>
      <Notice tone="warning" className="items-center">
        <AlertTriangle aria-hidden="true" />
        <div className="flex flex-wrap items-center justify-between gap-3">
          <p>
            {what}
            {stale
              ? ` are as read at ${readTime(stale.readAt)}; the refresh at ${readTime(stale.failedAt)} failed.`
              : ' are not known: OpenAlgo could not read them.'}
          </p>
          <Button variant="outline" size="sm" className="max-md:h-11" onClick={onRetry}>
            Try again
          </Button>
        </div>
      </Notice>
    </div>
  )
}
