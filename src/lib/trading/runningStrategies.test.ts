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

  it('says that it may hold it while an order of it has no answer', () => {
    const [words] = runningInWords(
      running([holding('EMA Cross', { quantity: null })]),
      'live',
      SBIN
    )
    expect(words).toMatch(/^EMA Cross is running and may hold this position\./)
    expect(words).toContain('can send the same quantity again')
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
})
