import { AlertTriangle } from 'lucide-react'
import { Alert, AlertDescription } from '@/components/ui/alert'
import type { StaleBook } from '@/hooks/useBookRead'
import { RULE } from '@/lib/classes'
import { readTime } from '@/lib/readTime'
import { cn } from '@/lib/utils'

/** Above a book whose last refresh failed: its rows are older than they look. */
export function BookStaleNote({ stale }: { stale: StaleBook | null }) {
  if (!stale) return null
  return (
    <div className={cn('bg-surface border-b border-line px-3 py-3 xl:px-4', RULE)}>
      <Alert variant="warning">
        <AlertTriangle />
        <AlertDescription>
          As read at {readTime(stale.readAt)}; the refresh at {readTime(stale.failedAt)} failed.
          {stale.reason && ` ${stale.reason}`}
        </AlertDescription>
      </Alert>
    </div>
  )
}
