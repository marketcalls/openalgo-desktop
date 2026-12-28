/**
 * Desktop: the example of the review of 28 December. A contract that OpenAlgo's own pages bought and
 * sold on an earlier day, and that a strategy trades today, showed the profit of that day as today's.
 */

import { renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { contractQuantities, holderName } from '@/lib/positionStrategies'
import type { Position, StrategyLeg } from '@/types/trading'
import type { GroupingType } from './PositionSettingsDialog'
import { usePositionRows } from './usePositionRows'

const CONTRACT = { symbol: 'NIFTY26JAN27FUT', exchange: 'NFO', product: 'NRML' }

function position(quantity: number, pnl: number): Position {
  return {
    ...CONTRACT,
    product: 'NRML',
    quantity,
    average_price: 105,
    ltp: 106,
    pnl,
    pnlpercent: 0,
  }
}

function leg(strategy: string, name: string, quantity: number, price: number, newest = quantity) {
  const manual = strategy !== name || strategy === 'Scalping'
  return {
    ...CONTRACT,
    strategy,
    name,
    manual,
    quantity,
    newest,
    average_price: price,
    today_realized_pnl: 0,
    alone: false,
    own_figures: false,
    confirmed: true,
  } as StrategyLeg
}

/** Who a position is shown under, with quantity and P&L. */
function shown(
  held: Position,
  legs: StrategyLeg[],
  grouping: GroupingType,
  strategy: string[] = []
) {
  const positions = [held]
  const quantities = contractQuantities(positions, 'live')
  const strategies = {
    state: 'ready' as const,
    mode: 'live' as const,
    legs,
    undecided: [],
    quantities,
  }
  const filters = { strategy, product: [], direction: [], exchange: [] }
  const quotes = new Map()
  const { result } = renderHook(() =>
    usePositionRows({
      positions,
      quotes,
      strategies,
      grouping,
      filters,
      sortColumn: null,
      sortDirection: 'asc',
    })
  )
  return result.current
}

const ORB = leg('ORB', 'ORB', 75, 105)
// Yesterday: 75 bought from Charts at 100 and sold from the scalping terminal at 110.
const SOLD = leg('Scalping', 'Scalping', -75, 110, 0)

describe('a profit that the pages made on an earlier day', () => {
  it('is not shown beside what a strategy bought today', () => {
    const { rows, stats } = shown(
      position(75, 75),
      [leg('chart-trading', 'Charts', 75, 100, 0), SOLD, ORB],
      'strategy'
    )
    const orb = rows.filter((row) => row.holder === 'strategy:ORB')
    expect(orb.map(({ quantity, pnl }) => [quantity, pnl])).toEqual([[75, 75]])
    expect(rows.map(({ pnl }) => pnl)).not.toContain(750)
    expect(stats.totalPnl).toBe(75)
  })

  it('is not added to what the trader bought from a page today', () => {
    // 75 more from Charts today at 105: the book has 150 at 102.5 there.
    const legs = [leg('chart-trading', 'Charts', 150, 102.5, 75), SOLD, ORB]
    for (const { rows } of [
      shown(position(150, 150), legs, 'strategy'),
      shown(position(150, 150), legs, 'none', ['page:Charts', 'manual']),
    ]) {
      const [own, ...more] = rows.filter((row) => row.holder !== 'strategy:ORB')
      expect(more).toEqual([])
      expect(own.quantity).toBe(75)
      // The orders say 825, and the broker 150 for the whole: not known.
      expect(own.pnl).toBeNull()
      expect(holderName(own.holder ?? '')).toBe('Charts')
    }
  })
})
