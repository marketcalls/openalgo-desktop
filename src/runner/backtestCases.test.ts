/**
 * One backtest engine, not two: the chart's Backtest panel and the Agent's
 * `run_backtest` make the same trades from the same inputs.
 *
 * The cases are worked out by hand (`src-tauri/tests/fixtures/agent_backtest/cases.json`).
 * Each is run as the panel runs it (`runBacktest` over the app's history route) and
 * as the Agent's job runs it (`runJob` over the job's channel), and both are held to
 * the numbers in the file, so neither can be right only by agreeing with the other.
 * The server build's engine is held to the same file by `tests/it/agent_backtest.rs`.
 */

import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import type { ChargeLine } from 'openalgo-script'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const post = vi.fn()
vi.mock('@/api/client', () => ({
  apiClient: { post: (...args: unknown[]) => post(...args) },
  fetchCSRFToken: vi.fn(),
}))

const { runBacktest } = await import('@/lib/trading/backtestRun')
const { foldBacktest } = await import('@/lib/trading/backtestFold')
const { clearInstrumentFacts } = await import('@/lib/trading/instrumentFacts')
const { runJob } = await import('./backtest')

type Trade = [string, number, number, number | null, number, number, string | null]

interface Case {
  name: string
  bars: 'daily' | 'minutes'
  lot: number
  capital: number
  size?: number
  /** The bar the days asked for begin with; the ones before it only warm up. */
  from?: number
  charges?: ChargeLine[]
  script: string
  trades: Trade[]
  net: number
  /** What the account is worth at the last bar, where a trade is still open. */
  end?: number
}

interface Series {
  interval: string
  first: number
  step: number
  rows: [number, number, number, number][]
}

const { bars: series, cases } = JSON.parse(
  readFileSync(
    join(import.meta.dirname, '../../src-tauri/tests/fixtures/agent_backtest/cases.json'),
    'utf8'
  )
) as { bars: Record<Case['bars'], Series>; cases: Case[] }

function historyOf(one: Case) {
  const { first, step, rows } = series[one.bars]
  return rows.map(([open, high, low, close], i) => ({
    timestamp: first + i * step,
    open,
    high,
    low,
    close,
    volume: 1000,
  }))
}

const factsOf = (one: Case) => ({
  status: 'success',
  instrument: {
    hasVolume: true,
    timezone: 'Asia/Kolkata',
    session: { start: '09:15', end: '15:30' },
    tickSize: 0.05,
    lotSize: one.lot,
    instrumentType: 'equity',
  },
})

const fromMs = (one: Case) => {
  const { first, step } = series[one.bars]
  return (first + (one.from ?? 0) * step) * 1000
}

/** A figure as it is shown: two engines may differ in the last bit of a sum. */
const money = (value: unknown) => Math.round(Number(value) * 100) / 100

/** The case as the chart's panel runs it, its form filled with the same values. */
async function byThePanel(one: Case) {
  const given = one.from !== undefined
  return runBacktest({
    file: 'case.oscript',
    source: one.script,
    symbol: 'SBIN',
    exchange: 'NSE',
    interval: series[one.bars].interval,
    startDate: '2026-01-05',
    endDate: '2026-01-20',
    apiKey: 'key',
    ...(given ? { inputs: { Capital: one.capital, units: one.size, tradeFrom: fromMs(one) } } : {}),
  })
}

/** The case as the Agent's job runs it. */
async function byTheAgent(one: Case) {
  const bars = vi.fn(async () => ({ status: 'success', data: historyOf(one) }))
  const result = await runJob(
    {
      script: one.script,
      symbol: 'SBIN',
      exchange: 'NSE',
      interval: series[one.bars].interval,
      from: fromMs(one),
      to: fromMs(one) + 30 * 86_400_000,
      capital: one.capital,
      size: one.size ?? null,
      facts: factsOf(one),
      charges: one.charges
        ? { currency: 'INR', digits: 2, intraday: [], delivery: one.charges }
        : null,
    },
    { bars },
    foldBacktest
  )
  if (result.outcome !== 'done') throw new Error(JSON.stringify(result))
  return result
}

beforeEach(() => {
  post.mockReset()
  clearInstrumentFacts()
  vi.unstubAllGlobals()
})

describe.each(cases)('$name', (one) => {
  it('gives these trades in the chart panel', async () => {
    post.mockResolvedValue({ data: { status: 'success', data: historyOf(one) } })
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(factsOf(one)), { status: 200 }))
    )
    const out = await byThePanel(one)
    expect(out.problem).toBeUndefined()
    const supplied = one.charges !== undefined
    expect(
      out.trades?.map((t) => [
        t.side,
        t.units,
        money(t.entryPrice),
        t.isOpen ? null : money(t.exitPrice),
        money(t.grossProfit),
      ])
    ).toEqual(one.trades.map((t) => t.slice(0, 5)))
    // The panel knows no rate card: its profit is the card's before charges.
    const charges = supplied ? one.trades.reduce((sum, t) => sum + t[5], 0) : 0
    expect(money(out.summary?.netProfit)).toBe(money(one.net + charges))
    expect(money(out.equity?.at(-1)?.equity)).toBe(
      money((one.end ?? one.capital + one.net) + charges)
    )
  })

  it('gives the same trades to the Agent', async () => {
    const out = await byTheAgent(one)
    expect(
      out.trades.map(([, , side, units, entry, exit, gross, charges, , , tag]) => [
        side,
        units,
        money(entry),
        exit === null ? null : money(exit),
        money(gross),
        money(charges),
        tag,
      ])
    ).toEqual(one.trades)
    expect(money(out.summary.netProfit)).toBe(one.net)
    expect(money(out.equity.at(-1)?.[1])).toBe(one.end ?? one.capital + one.net)
    // The days before the first one only warm up: they are no part of the result.
    expect(out.equity).toHaveLength(historyOf(one).length - (one.from ?? 0))
  })
})
