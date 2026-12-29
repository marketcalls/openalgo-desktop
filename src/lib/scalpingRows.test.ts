import { describe, expect, it } from 'vitest'
import type { SLState } from '@/hooks/useTrailingSL'
import type { StopExitState } from '@/types/scalping'
import type { Position, Trade } from '@/types/trading'
import { BOOK_EVENTS, buildPositionRows, readPositions } from './scalpingRows'

const SYM = 'NIFTY16JUN2623600CE'

const pos = (o: Partial<Position>): Position => ({
  symbol: SYM,
  exchange: 'NFO',
  product: 'NRML',
  quantity: 0,
  average_price: 0,
  ltp: 0,
  pnl: 0,
  pnlpercent: 0,
  ...o,
})

const trade = (o: Partial<Trade>): Trade =>
  ({
    symbol: SYM,
    exchange: 'NFO',
    product: 'NRML',
    action: 'BUY',
    quantity: 0,
    average_price: 0,
    trade_value: 0,
    orderid: 'o1',
    timestamp: '2026-06-14 10:00:00',
    ...o,
  }) as Trade

describe('buildPositionRows', () => {
  it('takes net qty from the positionbook (authoritative), not trade imbalance', () => {
    // Today's trades net -65, but the leg is absent from the positionbook (closed) ->
    // must read flat, not a phantom open short. (Regression test for the F6 bug.)
    const trades = [
      trade({ action: 'BUY', quantity: 9685, average_price: 179 }),
      trade({ action: 'SELL', quantity: 9750, average_price: 179 }),
    ]
    const r = buildPositionRows([], trades, {}).find((x) => x.symbol === SYM)
    expect(r?.netQty).toBe(0)
    expect(r?.side).toBe('-')
  })

  it('uses the BROKER position average (not today VWAP) for unrealized P&L', () => {
    // Bought 130 today @100 VWAP, but broker avg is 90 (carried lot). Net +65 @ ltp 110.
    const trades = [trade({ action: 'BUY', quantity: 130, average_price: 100 })]
    const positions = [pos({ quantity: 65, average_price: 90, ltp: 110 })]
    const r = buildPositionRows(positions, trades, {})[0]
    expect(r.netQty).toBe(65)
    expect(r.avgPrice).toBe(90) // broker avg, not 100
    expect(r.unrealizedPnl).toBe((110 - 90) * 65) // 1300, not (110-100)*65=650
  })

  it('short position: SELL side, unrealized from broker avg', () => {
    const r = buildPositionRows([pos({ quantity: -65, average_price: 200, ltp: 180 })], [], {})[0]
    expect(r.side).toBe('SELL')
    expect(r.unrealizedPnl).toBe((200 - 180) * 65) // 1300
  })

  it('computes realized P&L from matched buy/sell and reads flat', () => {
    const trades = [
      trade({ action: 'BUY', quantity: 65, average_price: 100 }),
      trade({ action: 'SELL', quantity: 65, average_price: 110 }),
    ]
    const r = buildPositionRows([], trades, {})[0]
    expect(r.realizedPnl).toBe((110 - 100) * 65) // 650
    expect(r.netQty).toBe(0)
  })

  it('scopes rows to trackedKeys', () => {
    const positions = [
      pos({ symbol: 'RELIANCE', exchange: 'NSE', product: 'MIS', quantity: 1, ltp: 1010 }),
    ]
    // empty tracked set -> account-wide position excluded
    expect(buildPositionRows(positions, [], {}, undefined, new Set())).toHaveLength(0)
    // included when tracked
    const tracked = new Set(['NSE:RELIANCE:MIS'])
    expect(buildPositionRows(positions, [], {}, undefined, tracked)).toHaveLength(1)
  })

  it('prefers liveLtp() over the positionbook ltp for unrealized P&L', () => {
    const positions = [pos({ quantity: 65, average_price: 90, ltp: 100 })]
    const liveLtp = () => 120
    const r = buildPositionRows(positions, [], {}, liveLtp)[0]
    expect(r.ltp).toBe(120)
    expect(r.unrealizedPnl).toBe((120 - 90) * 65)
  })

  it('coerces string numerics from the live PositionBook contract (#1532)', () => {
    // Live brokers (e.g. Zerodha) return PositionBook numerics as strings, per
    // the documented API contract: { quantity: "-1", average_price: "83.74", ... }.
    // The row must be numeric so the UI can call avgPrice.toFixed() without crashing.
    const livePos = {
      symbol: SYM,
      exchange: 'NFO',
      product: 'NRML',
      quantity: '65',
      average_price: '90.5',
      ltp: '110.25',
      pnl: '0',
      pnlpercent: '0',
    } as unknown as Position
    const liveTrade = {
      symbol: SYM,
      exchange: 'NFO',
      product: 'NRML',
      action: 'BUY',
      quantity: '65',
      average_price: '90.5',
      trade_value: '5882.5',
      orderid: 'o1',
      timestamp: '2026-06-14 10:00:00',
    } as unknown as Trade
    const r = buildPositionRows(readPositions([livePos]), [liveTrade], {})[0]
    expect(typeof r.avgPrice).toBe('number')
    expect(typeof r.netQty).toBe('number')
    expect(typeof r.ltp).toBe('number')
    expect(typeof r.buyAvg).toBe('number')
    expect(r.netQty).toBe(65)
    expect(r.avgPrice).toBe(90.5)
    expect(r.unrealizedPnl).toBe((110.25 - 90.5) * 65)
    expect(r.avgPrice?.toFixed(2)).toBe('90.50')
  })

  // Text or nothing where a price should be, as `Position` cannot say.
  it.each([
    ['no last price', { average_price: '90.50', ltp: 'NA' }, 90.5, null],
    ['an empty last price', { average_price: '90.50', ltp: '' }, 90.5, null],
    ['a last price of 0', { average_price: '90.50', ltp: 0 }, 90.5, null],
    ['no average price', { average_price: null, ltp: '110.25' }, null, 110.25],
    ['an average price of 0', { average_price: '0.00', ltp: '110.25' }, null, 110.25],
  ])('shows no P&L with %s, never a loss against 0', (_name, prices, avgPrice, ltp) => {
    const book = readPositions([{ ...pos({ quantity: 65 }), ...prices } as unknown as Position])
    const r = buildPositionRows(book, [], {})[0]
    expect(r).toMatchObject({ netQty: 65, avgPrice, ltp, unrealizedPnl: null, totalPnl: null })
  })

  it('knows only the open position while the trades of the day are not read', () => {
    const r = buildPositionRows([pos({ quantity: 75, average_price: 83.74, ltp: 85.1 })], null, {})
    expect(r).toHaveLength(1)
    expect(r[0].unrealizedPnl).toBeCloseTo(102)
    expect(r[0]).toMatchObject({
      netQty: 75,
      avgPrice: 83.74,
      realizedPnl: null,
      totalPnl: null,
      buyQty: null,
      buyAvg: null,
      sellQty: null,
      sellAvg: null,
    })
  })

  describe('a stop that does not protect its row', () => {
    const stop = (over: Partial<SLState>): Record<string, SLState> => ({
      [`NFO:${SYM}:NRML`]: {
        symbol: SYM,
        exchange: 'NFO',
        product: 'NRML',
        side: 'BUY',
        entry: 100,
        quantity: 65,
        initialSl: 95,
        trailingEnabled: false,
        trailingStep: 0,
        highestPrice: 100,
        lowestPrice: 100,
        currentSl: 95,
        target: 0,
        active: true,
        ...over,
      },
    })
    const exit = (state: StopExitState) => ({ state, message: 'No margin' })
    const issue = (quantity: number, over: Partial<SLState>) =>
      buildPositionRows([pos({ quantity })], [], stop(over))[0].stopIssue

    // OpenAlgo keeps a target alone with a stop no price reaches.
    it.each([
      ['a long', 65, { currentSl: 0 }],
      ['a short', -65, { side: 'SELL' as const, currentSl: Number.MAX_SAFE_INTEGER }],
    ])('shows no stop on %s with only a target', (_name, quantity, over) => {
      const rows = buildPositionRows([pos({ quantity })], [], stop({ target: 110, ...over }))
      expect(rows[0]).toMatchObject({ sl: null, target: 110 })
    })

    it.each([
      ['a watched stop of its side', 65, { watched: true }, null],
      ['a stop nobody has said it of', 65, {}, 'not_known'],
      ['a stop without prices', 65, { watched: false }, 'not_watched'],
      ['a stop for a short', 65, { side: 'SELL' as const }, 'wrong_side'],
      ['a stop for a long on a short', -65, { watched: false }, 'wrong_side'],
      ['a stop behind an order', 65, { watched: false, waitsFor: 'order 7' }, 'on_hold'],
      ['a closed position', 0, { side: 'SELL' as const, watched: false }, null],
      ['an exit that is refused', 65, { watched: true, exit: exit('retrying') }, 'retrying'],
      ['one that is refused, without prices', 65, { exit: exit('retrying') }, 'not_known'],
      [
        'one that is refused, behind an order',
        65,
        { watched: true, waitsFor: 'order 7', exit: exit('retrying') },
        'on_hold',
      ],
      [
        'an order nobody has confirmed',
        65,
        { watched: false, waitsFor: 'your Close of 65', exit: exit('needs_you') },
        'needs_you',
      ],
      [
        'an order nobody has confirmed on a short',
        -65,
        { exit: exit('needs_you_retrying') },
        'wrong_side',
      ],
    ])('%s', (_name, quantity, over, want) => {
      expect(issue(quantity, over)).toBe(want)
    })

    // Neither a stop-loss nor a target is on it: nothing waits for a price or an
    // order, and nothing is for the other side.
    it.each([
      ['a long', 65, { side: 'BUY' as const, currentSl: 0 }],
      ['a short', -65, { side: 'SELL' as const, currentSl: Number.MAX_SAFE_INTEGER }],
      ['a short, from a long', -65, { side: 'BUY' as const, currentSl: 0 }],
    ])('says that nothing is set on %s', (_name, quantity, none) => {
      const neither = (over: Partial<SLState>) =>
        buildPositionRows([pos({ quantity })], [], stop({ ...none, target: 0, ...over }))[0]
      for (const over of [{}, { watched: true }, { watched: false }, { waitsFor: 'order 7' }]) {
        const row = neither(over)
        expect([row.sl, row.target]).toEqual([null, null])
        expect([row.stopIssue, row.stopAlso]).toEqual(['nothing_set', null])
      }
      const row = neither({ watched: false, exit: exit('needs_you') })
      expect([row.stopIssue, row.stopAlso]).toEqual(['needs_you', 'nothing_set'])
    })

    // A stop that needs the trader, or waits for an order, protected the rest
    // of the position by its note, while no price reached it at all.
    it.each([
      ['an order nobody has confirmed', false, { exit: exit('needs_you') }, 'not_watched'],
      ['the same with a refusal', false, { exit: exit('needs_you_retrying') }, 'not_watched'],
      ['a stop behind an order', false, { waitsFor: 'order 7' }, 'not_watched'],
      ['one nobody has said it of', undefined, { exit: exit('needs_you') }, 'not_known'],
      ['one with its prices', true, { exit: exit('needs_you') }, null],
      ['nothing else to say', false, {}, null],
      ['a stop for a short', false, { side: 'SELL' as const }, null],
    ])('says beside it that no prices come: %s', (_name, watched, over, want) => {
      const rows = buildPositionRows([pos({ quantity: 65 })], [], stop({ watched, ...over }))
      expect(rows[0].stopAlso).toBe(want)
    })
  })

  describe('MTM across partial exits and re-entries (#2434)', () => {
    // Buy 1 unit at 100, 110 and 120, sell 1 at 130, later buy 1 more at 105, then sell
    // the remaining 3 at 125. The broker (and the sandbox) carries the open quantity at
    // its weighted average cost and books each exit against that average.
    const buys = [
      trade({ action: 'BUY', quantity: 1, average_price: 100 }),
      trade({ action: 'BUY', quantity: 1, average_price: 110 }),
      trade({ action: 'BUY', quantity: 1, average_price: 120 }),
    ]
    const firstExit = trade({ action: 'SELL', quantity: 1, average_price: 130 })
    const reEntry = trade({ action: 'BUY', quantity: 1, average_price: 105 })
    const finalExit = trade({ action: 'SELL', quantity: 3, average_price: 125 })

    it('after a partial exit: realized from the exit, unrealized on the rest', () => {
      const positions = [pos({ quantity: 2, average_price: 110, ltp: 115 })]
      const r = buildPositionRows(positions, [...buys, firstExit], {})[0]
      expect(r.realizedPnl).toBeCloseTo(20) // (130 - 110) x 1
      expect(r.unrealizedPnl).toBeCloseTo(10) // (115 - 110) x 2
      expect(r.totalPnl).toBeCloseTo(30)
    })

    it('a buy after the partial exit does not re-price the earlier exit', () => {
      const avg = (2 * 110 + 105) / 3
      const positions = [pos({ quantity: 3, average_price: avg, ltp: 115 })]
      const r = buildPositionRows(positions, [...buys, firstExit, reEntry], {})[0]
      expect(r.realizedPnl).toBeCloseTo(20) // was 21.25: (130 - day buy avg 108.75) x 1
      expect(r.unrealizedPnl).toBeCloseTo((115 - avg) * 3)
      // Total MTM = sold - bought + open qty at LTP = 130 - 435 + 3 x 115
      expect(r.totalPnl).toBeCloseTo(40)
    })

    it('after the final exit: realized is the whole day and the leg is flat', () => {
      const r = buildPositionRows([], [...buys, firstExit, reEntry, finalExit], {})[0]
      expect(r.netQty).toBe(0)
      expect(r.unrealizedPnl).toBe(0)
      expect(r.realizedPnl).toBeCloseTo(505 - 435) // 70
    })

    it('the total stays right when the broker reports a net average instead', () => {
      // Some brokers fold the booked profit into the open average: (435 - 130) / 3.
      const netAvg = (435 - 130) / 3
      const positions = [pos({ quantity: 3, average_price: netAvg, ltp: 115 })]
      const r = buildPositionRows(positions, [...buys, firstExit, reEntry], {})[0]
      expect(r.realizedPnl).toBeCloseTo(0) // the booked profit sits in the average
      expect(r.unrealizedPnl).toBeCloseTo((115 - netAvg) * 3)
      expect(r.totalPnl).toBeCloseTo(40)
    })

    it('short side: re-entry after a partial cover keeps the cover booked', () => {
      const trades = [
        trade({ action: 'SELL', quantity: 2, average_price: 200 }),
        trade({ action: 'BUY', quantity: 1, average_price: 190 }), // cover 1: +10
        trade({ action: 'SELL', quantity: 1, average_price: 230 }), // re-enter short
      ]
      const avg = (200 + 230) / 2
      const positions = [pos({ quantity: -2, average_price: avg, ltp: 210 })]
      const r = buildPositionRows(positions, trades, {})[0]
      expect(r.side).toBe('SELL')
      expect(r.realizedPnl).toBeCloseTo(10) // the matched-average formula gave 20
      expect(r.unrealizedPnl).toBeCloseTo((avg - 210) * 2)
      expect(r.totalPnl).toBeCloseTo(630 - 190 - 2 * 210) // 20
    })

    it('a leg opened today with no exit realizes exactly zero at every LTP', () => {
      // net x LTP - unrealized cancels on paper only; in floating point it left about
      // -1e-13, which the table printed as a red "-0.00" that flickered with the price.
      const legs = [
        {
          trades: [
            trade({ action: 'BUY', quantity: 75, average_price: 101.35 }),
            trade({ action: 'BUY', quantity: 75, average_price: 102.05 }),
          ],
          position: { quantity: 150, average_price: 101.7 },
        },
        {
          trades: [trade({ action: 'BUY', quantity: 65, average_price: 187.45 })],
          position: { quantity: 65, average_price: 187.45 },
        },
        {
          trades: [
            trade({ action: 'SELL', quantity: 75, average_price: 99.95 }),
            trade({ action: 'SELL', quantity: 75, average_price: 100.15 }),
          ],
          position: { quantity: -150, average_price: 100.05 },
        },
      ]
      for (const leg of legs) {
        for (let tick = 0; tick < 2000; tick++) {
          const ltp = 50 + tick * 0.05
          const r = buildPositionRows([pos({ ...leg.position, ltp })], leg.trades, {})[0]
          expect(r.realizedPnl).toBe(0)
          expect(r.realizedPnl?.toFixed(2)).toBe('0.00')
        }
      }
    })

    it('rounding residue under half a paisa reads as zero, a real paisa does not', () => {
      // Bought 1 at 128.05 and 1 at 128.15, sold 2 at 128.1: flat, nothing made or
      // lost, but the sums differ by about -5.7e-14.
      const flat = buildPositionRows(
        [],
        [
          trade({ action: 'BUY', quantity: 1, average_price: 128.05 }),
          trade({ action: 'BUY', quantity: 1, average_price: 128.15 }),
          trade({ action: 'SELL', quantity: 2, average_price: 128.1 }),
        ],
        {}
      )[0]
      expect(flat.realizedPnl).toBe(0)
      expect(flat.totalPnl?.toFixed(2)).toBe('0.00')
      const paisa = buildPositionRows(
        [],
        [
          trade({ action: 'BUY', quantity: 1, average_price: 100 }),
          trade({ action: 'SELL', quantity: 1, average_price: 100.01 }),
        ],
        {}
      )[0]
      expect(paisa.realizedPnl).toBeCloseTo(0.01)
    })

    it('a lot carried in from an earlier day keeps the matched-quantity estimate', () => {
      // Positionbook holds 3 but today shows only a sell of 1: a carried lot.
      const trades = [trade({ action: 'SELL', quantity: 1, average_price: 130 })]
      const positions = [pos({ quantity: 3, average_price: 110, ltp: 115 })]
      const r = buildPositionRows(positions, trades, {})[0]
      expect(r.realizedPnl).toBe(0) // no buy today to match against
      expect(r.unrealizedPnl).toBeCloseTo(15)
    })

    it('a carried lot with a buy and a sell today matches the traded quantity', () => {
      // Positionbook holds 3; today bought 1 at 100 and sold 1 at 130, so 3 were carried.
      const trades = [
        trade({ action: 'BUY', quantity: 1, average_price: 100 }),
        trade({ action: 'SELL', quantity: 1, average_price: 130 }),
      ]
      const positions = [pos({ quantity: 3, average_price: 110, ltp: 115 })]
      const r = buildPositionRows(positions, trades, {})[0]
      expect(r.realizedPnl).toBeCloseTo(30) // (130 - 100) x 1 matched today
      expect(r.unrealizedPnl).toBeCloseTo(15) // (115 - 110) x 3
      expect(r.totalPnl).toBeCloseTo(45)
    })
  })
})

// Nubra has one word for a carried position: it takes NRML and shows CNC.
describe('a carried position under the word of the broker', () => {
  const stop = { currentSl: 95, side: 'BUY', watched: true } as SLState
  const rowsOf = (exchange: string, product: Position['product'], listed: string) =>
    buildPositionRows(
      [pos({ exchange, product, quantity: 65, average_price: 100, ltp: 101 })],
      [trade({ exchange, product, action: 'BUY', quantity: 65, average_price: 100 })],
      { [`${exchange}:${SYM}:${listed}`]: stop },
      undefined,
      new Set([`${exchange}:${SYM}:${listed}`])
    )

  it.each(['NFO', 'BFO', 'MCX'])('is the NRML position on %s, with its stop', (exchange) => {
    const rows = rowsOf(exchange, 'CNC', 'NRML')
    expect(rows).toHaveLength(1)
    expect(rows[0]).toMatchObject({ product: 'NRML', netQty: 65, side: 'BUY', sl: 95 })
  })

  it.each([
    ['an intraday position', 'NFO', 'MIS', 'NRML'],
    ['the other way round', 'NFO', 'CNC', 'MIS'],
    ['delivered shares', 'NSE', 'CNC', 'NRML'],
  ] as const)('is not %s', (_, exchange, product, listed) => {
    expect(rowsOf(exchange, product, listed)).toEqual([])
  })
})

describe('BOOK_EVENTS', () => {
  it("includes the broker's later status for a resting order, so a fill or a rejection refreshes the books", () => {
    expect(BOOK_EVENTS).toContain('order_update')
  })
})
