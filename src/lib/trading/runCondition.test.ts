import { describe, expect, it } from 'vitest'
import type { RunningStrategy } from '@/api/openscriptRunner'
import { runCondition } from './runCondition'

const run = (over: Partial<RunningStrategy> = {}): RunningStrategy => ({
  id: 'd1',
  deployment: 'd1',
  file: 'ema.oscript',
  state: 'running',
  symbol: 'SBIN',
  exchange: 'NSE',
  interval: '5m',
  product: 'MIS',
  pid: 1,
  started_at: null,
  log: null,
  ...over,
})

describe('what a held-up run says', () => {
  it('says nothing of a run that is up, or of no run', () => {
    expect(runCondition(run())).toBeNull()
    expect(runCondition(run({ awaiting_confirmation: false }))).toBeNull()
    expect(runCondition(null)).toBeNull()
  })

  it('tells the trader to press Stop again while a close is pending', () => {
    const said = runCondition(run({ state: 'close_pending', awaiting_confirmation: true }))
    expect(said?.label).toBe('close pending')
    expect(said?.title).toContain('press Stop again')
  })

  it('tells the trader to check the order book while an order is unconfirmed', () => {
    const said = runCondition(run({ awaiting_confirmation: true }))
    expect(said?.label).toBe('order unconfirmed')
    expect(said?.title).toContain('Check your order book')
  })
})
