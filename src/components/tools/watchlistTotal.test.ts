import { describe, expect, it } from 'vitest'
import { watchlistTotal } from './watchlistTotal'

describe('watchlistTotal', () => {
  it('sums the strategies whose P&L is known and counts the rest', () => {
    expect(
      watchlistTotal([
        { pnl: 500, priced: true },
        { pnl: 0, priced: false },
        { pnl: -200, priced: true },
      ])
    ).toEqual({ total: 300, unpriced: 1 })
  })

  it('has no total when no strategy is priced, rather than zero', () => {
    expect(watchlistTotal([{ pnl: 0, priced: false }])).toEqual({ total: null, unpriced: 1 })
  })

  it('keeps a real zero', () => {
    expect(watchlistTotal([{ pnl: 0, priced: true }])).toEqual({ total: 0, unpriced: 0 })
  })
})
