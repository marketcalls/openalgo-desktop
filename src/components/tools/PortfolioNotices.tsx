import { TriangleAlert } from 'lucide-react'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'

/**
 * Desktop additions to the web's Strategy Portfolio page.
 */

/**
 * A watchlist that failed to load, said over what it last showed. The web
 * replaces the list with an empty one, which reads as "you have no saved
 * strategies" (TOOLS-11).
 */
export function WatchlistLoadError({
  label,
  loadedOnce,
  onRetry,
}: {
  label: string
  loadedOnce: boolean
  onRetry: () => void
}) {
  return (
    <div className={cn('border-b bg-surface px-4 py-3 md:px-6', RULE_LINE)}>
      <Alert variant="warning">
        <TriangleAlert />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span>
            {loadedOnce
              ? `Could not refresh your ${label} strategies. The list below is from the last successful load.`
              : `Could not load your ${label} strategies. They are not shown, not deleted.`}
          </span>
          <Button variant="outline" size="sm" className="max-md:h-11" onClick={onRetry}>
            Retry
          </Button>
        </div>
      </Alert>
    </div>
  )
}

/** How many strategies the cumulative figure leaves out, because an open leg has no price. */
export function UnpricedNote({ count }: { count: number }) {
  if (count === 0) return null
  return (
    <span className="text-xs leading-4 text-text-3">
      {count === 1 ? '1 strategy has' : `${count} strategies have`} an open leg with no price and{' '}
      {count === 1 ? 'is' : 'are'} not counted.
    </span>
  )
}
