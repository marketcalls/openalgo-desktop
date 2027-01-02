/**
 * Every strategy the Backtesting skill shows runs as the Agent runs it: it
 * compiles, takes the capital, the size and the first day, trades, and is no kind
 * the app refuses. A skill that teaches what is then refused would cost the trader
 * every try.
 */

import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { foldBacktest } from '@/lib/trading/backtestFold'
import { type JobBars, runJob } from './backtest'

const SKILL = join(process.cwd(), '.claude/skills/backtesting')
const DAY = 86_400
/** Thursday 1 January 2026 at 09:15 in India, in epoch seconds. */
const OPEN = 1_767_239_100
const DAYS = 2_000
const FIRST_DAY = 300

/** A price that wanders in long waves with a little noise, always the same. */
function walk(bars: number) {
  let seed = 7
  const noise = () => {
    seed = (seed * 48_271) % 2_147_483_647
    return seed / 2_147_483_647 - 0.5
  }
  const wave = (i: number) => Math.sin(i / 23) * 18 + Math.sin(i / 61) * 25
  return Array.from({ length: bars }, (_, i) => 500 + i * 0.2 + wave(i) + noise() * 6)
}

function bars(times: number[]) {
  const closes = walk(times.length)
  return times.map((timestamp, i) => {
    const open = closes[i - 1] ?? closes[i]
    const close = closes[i]
    const [high, low] = [Math.max(open, close) + 1, Math.min(open, close) - 1]
    return { timestamp, open, high, low, close, volume: 10_000 }
  })
}

const daily = bars(Array.from({ length: DAYS }, (_, i) => OPEN + i * DAY))
const fiveMinutes = bars(
  Array.from({ length: 40 * 75 }, (_, i) => OPEN + Math.floor(i / 75) * DAY + (i % 75) * 300)
)

async function run(script: string, interval: string) {
  const rows = interval === 'D' ? daily : fiveMinutes
  const day = interval === 'D' ? FIRST_DAY : 10
  const read: JobBars = async () => ({ status: 'success', data: rows })
  const result = await runJob(
    {
      script,
      symbol: 'NIFTY28JAN27FUT',
      exchange: 'NFO',
      interval,
      from: (OPEN + day * DAY) * 1000,
      to: (OPEN + 2 * DAYS * DAY) * 1000,
      capital: 250_000,
      size: script.includes('"Size"') ? 130 : null,
      facts: {
        status: 'success',
        instrument: { hasVolume: true, timezone: 'Asia/Kolkata', tickSize: 0.05, lotSize: 65 },
      },
    },
    { bars: read },
    foldBacktest
  )
  if (result.outcome !== 'done') throw new Error(JSON.stringify(result))
  return { result, from: (OPEN + day * DAY) * 1000 }
}

const pages = readdirSync(join(SKILL, 'examples')).sort()
const inTheText = [
  ...readFileSync(join(SKILL, 'SKILL.md'), 'utf8').matchAll(/```\n(version 1[\s\S]*?)```/g),
].map((found) => found[1])

describe('the strategies of the Backtesting skill', () => {
  it('are the ones its table names', () => {
    const text = readFileSync(join(SKILL, 'SKILL.md'), 'utf8')
    const named = [...text.matchAll(/`examples\/([\w-]+\.oscript)`/g)].map((found) => found[1])
    expect(named.sort()).toEqual(pages)
    expect(inTheText).toHaveLength(1)
  })

  it.each([
    ...pages.map((name) => [name, readFileSync(join(SKILL, 'examples', name), 'utf8')] as const),
    ['SKILL.md', inTheText[0]] as const,
  ])('%s runs, and trades only from the first day', async (name, script) => {
    const interval = name.startsWith('opening-range') ? '5m' : 'D'
    const { result, from } = await run(script, interval)
    expect(result.warm).toBe(true)
    expect(result.summary.capital).toBe(250_000)
    expect(result.trades.length).toBeGreaterThan(1)
    expect(result.trades.every(([opened]) => opened >= from)).toBe(true)
    expect(result.trades.every(([, , , units]) => Number.isInteger(units) && units > 0)).toBe(true)
  })

  it('leaves the opening range strategy flat every evening, with one trade a day', async () => {
    const script = readFileSync(join(SKILL, 'examples/opening-range-breakout.oscript'), 'utf8')
    const { result } = await run(script, '5m')
    const day = (ms: number | null) => Math.floor(((ms ?? 0) / 1000 - OPEN) / DAY)
    const opened = result.trades.map((trade) => day(trade[0]))
    expect(new Set(opened).size).toBe(opened.length)
    for (const trade of result.trades) expect(day(trade[1])).toBe(day(trade[0]))
  })

  it('takes the size asked for, and both sides, in the one for futures', async () => {
    const script = readFileSync(join(SKILL, 'examples/donchian-futures.oscript'), 'utf8')
    const { result } = await run(script, 'D')
    expect(new Set(result.trades.map((trade) => trade[3]))).toEqual(new Set([130]))
    expect(new Set(result.trades.map((trade) => trade[2]))).toEqual(new Set(['long', 'short']))
  })
})
