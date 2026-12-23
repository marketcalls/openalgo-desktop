// pages/strategy/RecordsUnavailable.tsx
// Desktop addition to the web's Detail page (SM-04). The server answers a
// failed read of a strategy's local records with an error, where the web's
// store answers an empty success; without this notice an empty table would
// stand in for "no orders" or "never ran" when the records were unreadable.

import { CircleAlert } from 'lucide-react'
import { INSET, RULE } from '@/components/strategy-module/strategyLook'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { cn } from '@/lib/utils'

export function RecordsUnavailable({ failed }: { failed: boolean }) {
  if (!failed) return null
  return (
    <div className={cn('bg-surface border-line border-b py-3', INSET, RULE)}>
      <Alert variant="destructive">
        <CircleAlert />
        <AlertDescription>
          Some of this strategy's records could not be read, so the orders, trades, positions,
          events or history below may be incomplete. Reload the page; if it keeps happening, restart
          the app.
        </AlertDescription>
      </Alert>
    </div>
  )
}
