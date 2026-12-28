import { useState } from 'react'
import { type HeldOrder, markHeldOrderNotPlaced } from '@/api/health'
import { Button } from '@/components/ui/button'
import { CardContent } from '@/components/ui/card'
import { readTime } from '@/lib/readTime'
import { showToast } from '@/utils/toast'
import { Panel } from './HealthParts'
import type { HealthRead } from './useHealthReads'

/** 44 high on a phone, where it is tapped. */
const ACTION = 'max-md:h-11 max-md:px-[15px] max-md:text-sm'

const heldKey = (order: HeldOrder) => `${order.owner}:${order.id}`

/** What stays true whatever the page could read. */
const STILL_HELD =
  "An order OpenAlgo holds stays held and is not sent again. Refresh to try again; until then, check the broker's order book."

/**
 * Desktop: live orders the broker did not confirm and does not show, or
 * whose cancel or change it refused while it shows them as rejected, held for
 * the trader's decision (P0-3). Marking one not placed, after a
 * confirmation, lets its position be managed again; `onResolved` then
 * refreshes the page.
 *
 * A list the page could not read is never shown as empty (PROD-PAR-01):
 * the orders last read stay listed, marked with when they were read, and a
 * list never read, or empty when last read, says the orders are not known.
 * Only a list read now and empty shows nothing.
 */
export function UnconfirmedOrders({
  read,
  onResolved,
}: {
  read: HealthRead<HeldOrder[]>
  onResolved: () => void
}) {
  const [confirmingHeld, setConfirmingHeld] = useState<string | null>(null)

  const handleNotPlaced = async (order: HeldOrder) => {
    try {
      await markHeldOrderNotPlaced(order.owner, order.id)
      showToast.success(
        'Marked as not placed. OpenAlgo does not wait for this order any longer.',
        'monitoring'
      )
      setConfirmingHeld(null)
      onResolved()
    } catch (_error) {
      showToast.error(
        'Could not mark the order as not placed. Refresh the page and try again.',
        'monitoring'
      )
    }
  }

  const orders = read.data
  const notRefreshed = read.failedAt !== null
  if (!orders || orders.length === 0) {
    return notRefreshed ? <UnconfirmedNotKnown read={read} /> : null
  }
  return (
    <Panel
      title={`Unconfirmed Orders (${orders.length})`}
      titleClassName="text-loss"
      className="border-r-0"
    >
      <div className="space-y-1 border-b border-grid px-(--card-pad) py-2 text-xs leading-4 text-text-2">
        <p>
          OpenAlgo cannot tell whether these orders are still working. They are not sent again.
          Check the broker's order book and trade book; if an order is not there, or has ended
          without filling, mark it as not placed, and OpenAlgo does not wait for it any longer.
        </p>
        {notRefreshed && (
          <p className="font-medium text-warning">
            Could not refresh this list at {readTime(read.failedAt)}; shown as read at{' '}
            {readTime(read.readAt)}. An order may have been found or settled since.
          </p>
        )}
      </div>
      <ul>
        {orders.map((order) => (
          <li
            key={heldKey(order)}
            className="flex flex-col gap-2 border-b border-grid bg-loss-soft px-(--card-pad) py-2 last:border-b-0 md:flex-row md:items-center md:gap-4"
          >
            <div className="min-w-0 flex-1">
              <p className="font-mono text-sm leading-5 font-medium break-words text-foreground">
                {order.action} {order.quantity} {order.symbol} ({order.exchange})
              </p>
              <p className="text-xs leading-4 text-text-2">{order.message}</p>
              <p className="text-xs leading-4 text-text-2">
                Since <span className="font-mono">{order.since}</span>
              </p>
            </div>
            <div className="flex shrink-0 gap-2">
              {confirmingHeld === heldKey(order) ? (
                <>
                  <Button
                    variant="danger-outline"
                    size="sm"
                    className={ACTION}
                    onClick={() => handleNotPlaced(order)}
                  >
                    Confirm not placed
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    className={ACTION}
                    onClick={() => setConfirmingHeld(null)}
                  >
                    Cancel
                  </Button>
                </>
              ) : (
                <Button
                  variant="outline"
                  size="sm"
                  className={ACTION}
                  onClick={() => setConfirmingHeld(heldKey(order))}
                >
                  Not placed
                </Button>
              )}
            </div>
          </li>
        ))}
      </ul>
    </Panel>
  )
}

/** The list could not be read now, and there is none to show as last read. */
function UnconfirmedNotKnown({ read }: { read: HealthRead<HeldOrder[]> }) {
  return (
    <Panel
      title="Unconfirmed Orders: not known"
      titleClassName="text-warning"
      className="border-r-0"
    >
      <CardContent className="text-sm leading-5 text-text-2">
        {read.data === null
          ? 'OpenAlgo could not read the orders waiting for your decision, so this page cannot show whether there are any.'
          : `There were none when last read at ${readTime(read.readAt)}, but the refresh at ${readTime(read.failedAt)} failed, so a newer one may not show.`}{' '}
        {STILL_HELD}
      </CardContent>
    </Panel>
  )
}
