import { describe, expect, it } from 'vitest'
import type { OptionData } from '@/types/option-chain'
import { chainValueText, formatPrice, legSpread, sideOiText } from './chainFormat'

const FIGURES = ['ltp', 'bid', 'ask', 'spread', 'bid_qty', 'ask_qty', 'oi', 'volume']

/** A leg as the server answers it when the broker sent no quote: 0 in every figure. */
const UNQUOTED: OptionData = {
  symbol: 'NIFTY29DEC2625750CE',
  label: 'ATM',
  ltp: 0,
  bid: 0,
  ask: 0,
  bid_qty: 0,
  ask_qty: 0,
  open: 0,
  high: 0,
  low: 0,
  prev_close: 0,
  volume: 0,
  oi: 0,
  lotsize: 75,
  tick_size: 0.05,
}
const texts = (leg: OptionData | null) =>
  Object.fromEntries(FIGURES.map((field) => [field, chainValueText(leg, field)]))
const allMissing = Object.fromEntries(FIGURES.map((field) => [field, '--']))

describe('chainValueText', () => {
  it('reads -- for every figure of a leg with no quote, never 0.00 or 0', () => {
    expect(texts(UNQUOTED)).toEqual(allMissing)
  })

  it('reads -- where a strike has no such leg', () => {
    expect(texts(null)).toEqual(allMissing)
  })

  it('keeps a volume and an open interest of 0 that came with a quote', () => {
    const listedToday = { ...UNQUOTED, bid: 1.05, bid_qty: 75 }
    expect(texts(listedToday)).toEqual({
      ...allMissing,
      bid: '1.05',
      bid_qty: '75',
      oi: '0',
      volume: '0',
    })
  })

  it('reads -- for open interest and volume when only the live feed has the leg', () => {
    const ticked = { ...UNQUOTED, ltp: 101.5, bid: 101.45, ask: 101.55, no_quote: true }
    expect(texts(ticked)).toMatchObject({ ltp: '101.50', oi: '--', volume: '--' })
  })

  it('writes the figures that came as before', () => {
    const leg = { ...UNQUOTED, ltp: 101.5, bid: 101.45, ask: 101.6, bid_qty: 75, ask_qty: 150 }
    expect(texts({ ...leg, oi: 1_250_000, volume: 45_500 })).toEqual({
      ltp: '101.50',
      bid: '101.45',
      ask: '101.60',
      spread: '0.15',
      bid_qty: '75',
      ask_qty: '150',
      oi: '12.5L',
      volume: '45.5K',
    })
  })

  it('reads -- for a Greek that could not be worked out, and 0.00 for one that is 0', () => {
    expect(chainValueText(UNQUOTED, 'theta')).toBe('--')
    expect(chainValueText({ ...UNQUOTED, theta: 0 }, 'theta')).toBe('0.00')
  })
})

describe('legSpread', () => {
  it('is not known until both sides are quoted, and 0 when they meet', () => {
    expect(legSpread({ ...UNQUOTED, bid: 10 })).toBeNull()
    expect(legSpread({ ...UNQUOTED, bid: 10, ask: 10 })).toBe(0)
    expect(chainValueText({ ...UNQUOTED, bid: 10, ask: 10 }, 'spread')).toBe('0.00')
  })
})

describe('the figures above the chain', () => {
  it('read -- for a spot price that did not come', () => {
    expect(formatPrice(0)).toBe('--')
    expect(formatPrice(undefined)).toBe('--')
    expect(formatPrice(25752.8)).toBe('25752.80')
  })

  it('read -- for the open interest of a side with no quote, and 0 for a quoted one', () => {
    const chain = [{ strike: 25750, ce: UNQUOTED, pe: { ...UNQUOTED, ltp: 90 } }]
    expect(sideOiText(chain, 'ce', 0)).toBe('--')
    expect(sideOiText(chain, 'pe', 0)).toBe('0')
  })
})
