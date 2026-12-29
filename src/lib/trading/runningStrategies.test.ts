import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { RunningHolding, RunningPositions } from '@/types/trading'

const api = vi.hoisted(() => ({ getRunningPositions: vi.fn() }))
vi.mock('@/api/trading', () => ({ tradingApi: api }))

import { readRunning, runningInWords } from './runningStrategies'

const SBIN = { symbol: 'SBIN', exchange: 'NSE', product: 'MIS' }
const holding = (name: string, more: Partial<RunningHolding> = {}): RunningHolding => ({
  kind: 'strategy',
  name,
  strategy_id: 7,
  ...SBIN,
  quantity: 100,
  stage: 'holds',
  ...more,
})
const script = (name: string, more: Partial<RunningHolding> = {}) =>
  holding(name, { kind: 'openscript', strategy_id: null, ...more })
const running = (
  held: RunningHolding[],
  unread: RunningPositions['unread'] = []
): RunningPositions => ({ status: 'success', mode: 'live', held, unread })

describe('reading the running strategies', () => {
  beforeEach(() => {
    api.getRunningPositions.mockReset()
  })

  it('gives the answer of the mode that was asked for', async () => {
    api.getRunningPositions.mockResolvedValue(running([]))
    expect(await readRunning('live')).toEqual(running([]))
    expect(api.getRunningPositions.mock.calls).toEqual([['live']])
  })

  it.each([
    ['an error', { ...running([]), status: 'error' }],
    ['the other mode', { ...running([]), mode: 'sandbox' }],
    ['no list of holdings', { status: 'success', mode: 'live', unread: [] }],
    ['no list of what is not read', { status: 'success', mode: 'live', held: [] }],
    ['a page instead of an answer', '<!doctype html>'],
    ['nothing', undefined],
  ])('takes %s for not read, never for none', async (_, reply) => {
    api.getRunningPositions.mockResolvedValue(reply)
    expect(await readRunning('live')).toBeNull()
  })

  it('takes a read that failed or timed out for not read', async () => {
    api.getRunningPositions.mockRejectedValue(new Error('timeout of 2000ms exceeded'))
    expect(await readRunning('live')).toBeNull()
  })
})

describe('what a question before a close says of them', () => {
  it('says nothing when none of them holds the position', () => {
    const others = [holding('EMA Cross', { symbol: 'INFY' }), holding('Swing', { product: 'NRML' })]
    expect(runningInWords(running(others), 'live', SBIN)).toEqual([])
    expect(runningInWords(running([]), 'live', null)).toEqual([])
  })

  it('names a strategy that holds it, what can happen, and where to close it instead', () => {
    expect(runningInWords(running([holding('EMA Cross')]), 'live', SBIN)).toEqual([
      'EMA Cross is running and still holds this position. It does not know of this close: its stop-loss, target or square-off can sell the same quantity again, which would open a new position the other way. To avoid that, use Close leg or Stop on the page of EMA Cross instead.',
    ])
  })

  it('names an OpenScript strategy with its own way out', () => {
    expect(runningInWords(running([script('Breakout', { quantity: -50 })]), 'live', SBIN)).toEqual([
      'The OpenScript strategy Breakout is running and still holds this position. It does not know of this close: its next exit can buy the same quantity again, which would open a new position the other way. To avoid that, press Stop for it in the Strategies panel in Charts instead.',
    ])
  })

  /** What it says of one strategy that is not simply holding the position. */
  const said = (held: RunningHolding) => {
    const words = runningInWords(running([held]), 'live', SBIN)
    expect(words).toHaveLength(1)
    return words[0]
  }

  it('points to Stop alone while the entry has not filled completely', () => {
    const unread = holding('EMA Cross', { quantity: null, stage: 'entering' })
    const words =
      'EMA Cross is running and may hold this position: its entry has not filled completely yet, as far as OpenAlgo knows. It does not know of this close: its stop-loss, target or square-off can send the same quantity again, which would open a new position the other way. To avoid that, press Stop on the page of EMA Cross instead: it cancels the rest of the entry and closes what has filled. Close leg works only once the entry has filled.'
    expect(said(unread)).toBe(words)
    expect(said({ ...unread, quantity: 25 })).toBe(words)
    expect(said(script('Breakout', { quantity: null, stage: 'entering' }))).toBe(
      'The OpenScript strategy Breakout is running and may hold this position: an order of it has not filled completely yet, as far as OpenAlgo knows. It does not know of this close: its next exit can send the same quantity again, which would open a new position the other way. To avoid that, press Stop for it in the Strategies panel in Charts instead: it cancels what is still open and closes what has filled.'
    )
  })

  it('tells of an exit that is already on its way, and offers no second one', () => {
    expect(said(holding('EMA Cross', { stage: 'leaving' }))).toBe(
      'EMA Cross has already sent an exit for this position, which has not filled completely yet, as far as OpenAlgo knows. If you close here too, both orders can fill, which would open a new position the other way. Check that exit in the Order Book first. If it is cancelled or refused, EMA Cross still counts the position as its own and can send another exit.'
    )
  })

  it('promises no stop-loss and no way out while an order has no answer', () => {
    const words = said(holding('EMA Cross', { quantity: null, stage: 'unanswered' }))
    expect(words).toBe(
      'EMA Cross is running and may hold this position: an entry it sent has had no answer yet. Until that is settled, no stop-loss, target or square-off is sent for it, and Close leg and Stop cannot close it. If the order is found after you close here, EMA Cross counts the position as its own and can send the same quantity again, which would open a new position the other way. Check Unconfirmed Orders on the Health page first.'
    )
    expect(words).not.toContain('instead')
  })

  it('says the same of an OpenScript strategy, also of what it is known to hold', () => {
    const rest =
      'Until that is settled, it sends no other order, and Stop cannot close its position. Once it is settled, its next exit can send the same quantity again, which would open a new position the other way. Check Unconfirmed Orders on the Health page first.'
    const order = 'an order it sent has had no answer yet.'
    expect(said(script('Breakout', { quantity: null, stage: 'unanswered' }))).toBe(
      `The OpenScript strategy Breakout is running and may hold this position: ${order} ${rest}`
    )
    expect(said(script('Breakout', { stage: 'unanswered' }))).toBe(
      `The OpenScript strategy Breakout is running and still holds this position, but ${order} ${rest}`
    )
  })

  it('does not say that a script sends nothing while an order of it waits for approval', () => {
    const rest =
      'It does not know of this close: an exit that you approve there later, or its next exit, can send the same quantity again, which would open a new position the other way. Stop cannot close its position while an order waits. To avoid that, approve or reject what waits, then press Stop for it in the Strategies panel in Charts instead.'
    const order = 'an order of it waits for your approval in the Action Center.'
    expect(said(script('Breakout', { quantity: null, stage: 'waiting' }))).toBe(
      `The OpenScript strategy Breakout is running and may hold this position: ${order} ${rest}`
    )
    expect(said(script('Breakout', { stage: 'waiting' }))).toBe(
      `The OpenScript strategy Breakout is running and still holds this position, but ${order} ${rest}`
    )
  })

  it('does not advise against closing what nothing watches', () => {
    expect(said(holding('EMA Cross', { quantity: null, stage: 'unwatched' }))).toBe(
      'EMA Cross may hold this position, but OpenAlgo does not watch it: its run could not be read back from its orders. No stop-loss, target or square-off is sent for it, and Close leg and Stop cannot close it. Closing here does not end the run. OpenAlgo tries to read it back at its next start. If it can, EMA Cross counts the position as its own again and can send the same quantity again, which would open a new position the other way, so look at the page of EMA Cross then.'
    )
  })

  it('gives each of them its own paragraph beside those that simply hold it', () => {
    const held = [
      holding('EMA Cross'),
      holding('Swing', { quantity: null, stage: 'entering' }),
      holding('Swing', { quantity: null, stage: 'entering' }),
      holding('RSI Dip', { stage: 'leaving' }),
    ]
    const words = runningInWords(running(held), 'live', SBIN)
    expect(words.map((line) => line.split(' ').slice(0, 2).join(' '))).toEqual([
      'EMA Cross',
      'Swing is',
      'RSI Dip',
    ])
  })

  it('names every strategy once when all positions are closed', () => {
    const held = [
      holding('EMA Cross'),
      holding('EMA Cross', { symbol: 'INFY', quantity: -10 }),
      holding('Swing', { symbol: 'TCS' }),
      script('Breakout'),
    ]
    const words = runningInWords(running(held), 'live', null)
    expect(words).toHaveLength(2)
    expect(words[0]).toMatch(/^EMA Cross and Swing are running and still hold a position\./)
    expect(words[0]).toContain('use Close leg or Stop on the page of each strategy instead')
    expect(words[1]).toMatch(/^The OpenScript strategy Breakout is running/)
  })

  it('names those it could not read, also when nothing is known to be held', () => {
    const unread = [{ kind: 'strategy', name: 'Swing', strategy_id: 9 } as const]
    expect(runningInWords(running([], unread), 'live', SBIN)).toEqual([
      'OpenAlgo could not read what Swing holds. An exit from there can send the same quantity again, which would open a new position the other way. Check your running strategies first.',
    ])
  })

  it('says so when nothing could be read', () => {
    const [words] = runningInWords(null, 'live', SBIN)
    expect(words).toMatch(
      /^OpenAlgo could not read whether a running strategy holds this position\./
    )
  })

  it('finds a crypto position in Live whatever product the broker reports', () => {
    const btc = { symbol: 'BTCUSD.P', exchange: 'CRYPTO', product: 'MIS' }
    const held = running([holding('Grid', { ...btc })])
    expect(runningInWords(held, 'live', { ...btc, product: 'NRML' })).toHaveLength(1)
    expect(runningInWords(held, 'sandbox', { ...btc, product: 'NRML' })).toEqual([])
  })

  // Nubra has one word for all that is carried: an NRML position is a CNC row there.
  it('finds a carried position under either word for it, in Live', () => {
    const option = { symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' }
    for (const [held, row] of [
      ['NRML', 'CNC'],
      ['CNC', 'NRML'],
    ]) {
      const own = running([holding('EMA Cross', { ...option, product: held })])
      expect(runningInWords(own, 'live', { ...option, product: row })).toHaveLength(1)
      expect(runningInWords(own, 'sandbox', { ...option, product: row })).toEqual([])
    }
  })

  it('keeps an intraday position, and shares that are owned, apart from it', () => {
    const none = (exchange: string, held: string, row: string) => {
      const own = running([holding('EMA Cross', { exchange, product: held })])
      expect(runningInWords(own, 'live', { symbol: 'SBIN', exchange, product: row })).toEqual([])
    }
    none('NFO', 'MIS', 'CNC')
    none('NFO', 'NRML', 'MIS')
    none('NSE', 'NRML', 'CNC')
    none('BSE', 'CNC', 'NRML')
  })

  // Motilal Oswal has one product for F&O. The answer names it for what is held, and the
  // Agent can ask for the other one.
  it('finds the one position of a broker that has no MIS on the exchange', () => {
    const option = { symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' }
    const own = running([holding('EMA Cross', { ...option, product: 'NRML' })])
    const asked = { ...option, product: 'MIS' }
    expect(runningInWords({ ...own, nrml_only: ['NFO', 'BFO'] }, 'live', asked)).toHaveLength(1)
    expect(runningInWords({ ...own, nrml_only: ['BFO'] }, 'live', asked)).toEqual([])
  })
})
