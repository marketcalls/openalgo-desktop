// pages/strategy/OtherModePositions.tsx
// Desktop addition to the web's Detail page (SM-03). The Positions tab shows
// the book of the run it is looking at, Live or Sandbox, and attributes to it
// only that mode's orders. A position this strategy's runs of the other mode
// still hold is listed here instead, apart from that book and its totals.

import { useMemo } from 'react'
import { type DerivedPosition, derivePositions } from '@/api/strategy_module'
import { RowFigure, StratPanel } from '@/components/strategy-module/StrategyParts'
import { sideBadge } from '@/components/strategy-module/strategyLook'
import { Badge } from '@/components/ui/badge'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { useMediaQuery } from '@/hooks/useMediaQuery'
import { PHONE_QUERY } from '@/lib/breakpoints'
import type { Order, RunMode } from '@/types/strategy_module'
import { brokerNumber } from './detail/detailFormat'
import { PhoneLine, PhoneRow, RowSymbol } from './detail/detailParts'
import { modeLabel, ordersOfMode, type RunModeIndex } from './runModes'

function ModeTag({ mode }: { mode: RunMode }) {
  return (
    <Badge variant={mode === 'live' ? 'warning' : 'secondary'} className="font-mono">
      {modeLabel(mode)}
    </Badge>
  )
}

function HeldPhoneRow({ row, mode }: { row: DerivedPosition; mode: RunMode }) {
  return (
    <PhoneRow
      title={
        <>
          <RowSymbol>{row.symbol}</RowSymbol>
          <Badge variant={sideBadge(row.side)}>{row.side}</Badge>
          <ModeTag mode={mode} />
        </>
      }
    >
      <PhoneLine>
        <span className="font-mono">{row.exchange}</span>
        <span className="font-mono">{row.product}</span>
        <RowFigure label="Net Qty" value={row.net_qty} />
        <RowFigure label="Avg Entry" value={brokerNumber(row.avg_entry_price)} />
      </PhoneLine>
    </PhoneRow>
  )
}

export function OtherModePositions({
  orders,
  modes,
  viewMode,
  product,
}: {
  orders: Order[]
  modes: RunModeIndex
  /** The mode of the book shown above; null when it is not known. */
  viewMode: RunMode | null
  product: string
}) {
  const phone = useMediaQuery(PHONE_QUERY)
  const otherMode: RunMode | null =
    viewMode === null ? null : viewMode === 'live' ? 'sandbox' : 'live'
  const held = useMemo(
    () =>
      otherMode === null
        ? []
        : derivePositions(ordersOfMode(orders, modes, otherMode), product).filter(
            (row) => row.net_qty !== 0
          ),
    [orders, modes, otherMode, product]
  )
  if (otherMode === null || viewMode === null || held.length === 0) return null
  return (
    <StratPanel
      title={`Held by earlier ${modeLabel(otherMode)} runs`}
      meta={`These positions come from this strategy's ${modeLabel(otherMode)} runs, so they are not part of the ${modeLabel(viewMode)} book above or its totals. Derived from the strategy's filled orders.`}
      contentClassName="p-0"
    >
      {phone ? (
        <ul>
          {held.map((row) => (
            <HeldPhoneRow
              key={`${row.symbol}-${row.exchange}-${row.product}`}
              row={row}
              mode={otherMode}
            />
          ))}
        </ul>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Symbol</TableHead>
              <TableHead>Exchange</TableHead>
              <TableHead>Product</TableHead>
              <TableHead>Mode</TableHead>
              <TableHead>Side</TableHead>
              <TableHead className="text-right">Net Qty</TableHead>
              <TableHead className="text-right">Avg Entry</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {held.map((row) => (
              <TableRow key={`${row.symbol}-${row.exchange}-${row.product}`}>
                <TableCell className="font-mono font-medium">{row.symbol}</TableCell>
                <TableCell className="font-mono text-xs">{row.exchange}</TableCell>
                <TableCell>
                  <Badge variant="outline">{row.product}</Badge>
                </TableCell>
                <TableCell>
                  <ModeTag mode={otherMode} />
                </TableCell>
                <TableCell>
                  <Badge variant={sideBadge(row.side)}>{row.side}</Badge>
                </TableCell>
                <TableCell className="text-right font-mono">{row.net_qty}</TableCell>
                <TableCell className="text-right font-mono">
                  {brokerNumber(row.avg_entry_price)}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </StratPanel>
  )
}
