/**
 * What the Agent's backtest job adds to the chart's own run: what it sends back
 * instead of running, the inputs it fills, whose charges are paid, and the three
 * questions it may ask the app. That its trades are the panel's is held by
 * `backtestCases.test.ts`.
 */

import { describe, expect, it, vi } from 'vitest'
import { foldBacktest } from '@/lib/trading/backtestFold'
import { type BacktestJob, type JobBars, type JobResult, MAX_TRADES, runJob } from './backtest'

const DAY = 86_400
const FIRST = 1_767_571_200
const CLOSES = [101, 102, 105, 107, 108, 102, 104, 109, 111, 112]

/** Ten daily bars that open where the one before closed. */
const ROWS = CLOSES.map((close, i) => {
  const open = CLOSES[i - 1] ?? 100
  return {
    timestamp: FIRST + i * DAY,
    open,
    high: Math.max(open, close) + 1,
    low: Math.min(open, close) - 1,
    close,
    volume: 1000,
  }
})

const facts = (lotSize = 1) => ({
  status: 'success',
  instrument: { hasVolume: true, timezone: 'Asia/Kolkata', tickSize: 0.05, lotSize },
})

function aJob(script: string, overrides: Partial<BacktestJob> = {}): BacktestJob {
  return {
    script: `version 1\n${script}`,
    symbol: 'SBIN',
    exchange: 'NSE',
    interval: 'D',
    from: (FIRST + 3 * DAY) * 1000,
    to: (FIRST + 30 * DAY) * 1000,
    capital: 100_000,
    size: null,
    facts: facts(),
    charges: null,
    ...overrides,
  }
}

const answers = (data: unknown[] = ROWS): JobBars =>
  vi.fn(async () => ({ status: 'success', data })) as unknown as JobBars

const run = (job: BacktestJob, bars = answers()) => runJob(job, { bars }, foldBacktest)

/** The problems a run was sent back with. */
function problems(result: JobResult) {
  if (result.outcome !== 'code') throw new Error(JSON.stringify(result).slice(0, 400))
  return result.problems
}

function done(result: JobResult) {
  if (result.outcome !== 'done') throw new Error(JSON.stringify(result).slice(0, 400))
  return result
}

const DECLARED = 'strategy("S", capital = 100000, qty = 10, product = "overnight")'
const BUY_AND_HOLD = `${DECLARED}\nif bar.isFirst\n    buy(tag = "Up")\n`

describe('a strategy that is sent back', () => {
  it('names the line the compiler stopped at, before any bar is asked for', async () => {
    const bars = answers()
    const result = await run(aJob(`${DECLARED}\nfast = emma(close, 3)\n`), bars)
    expect(problems(result)).toEqual([
      expect.objectContaining({
        line: 3,
        code: 'OS2001',
        source: 'fast = emma(close, 3)',
        fix: expect.stringContaining('ema'),
      }),
    ])
    expect(bars).not.toHaveBeenCalled()
  })

  it('says a study places no orders', async () => {
    const [problem] = problems(await run(aJob('study("S")\nplot(close, "c")\n')))
    expect(problem.message).toContain('This script is a study')
  })

  it.each(['exit(tag = "Up", stop = close - 1)', 'order.bracket("Up", loss = 1, profit = 2)'])(
    'does not run %s, which the engine never fills',
    async (call) => {
      const bars = answers()
      const script = `${DECLARED}\nif bar.isFirst\n    buy(tag = "Up")\n    ${call}\n`
      const [problem] = problems(await run(aJob(script), bars))
      expect(problem.message).toContain('never fills those')
      expect(problem.fix).toContain('pos.avgPrice')
      expect(bars).not.toHaveBeenCalled()
    }
  )

  it('does not run closeOnSessionEnd, which the engine does not do', async () => {
    const script = BUY_AND_HOLD.replace('qty = 10', 'qty = 10, closeOnSessionEnd = true')
    const [problem] = problems(await run(aJob(script)))
    expect(problem.message).toContain('stays open overnight')
  })

  it('does not run a count of lots, and says how many units one lot is', async () => {
    const lots = BUY_AND_HOLD.replace('qty = 10', 'qty = 1, qtyType = "lots"')
    const script = `${lots}if bar.index == 5\n    close()\n`
    const [problem] = problems(await run(aJob(script, { facts: facts(65) })))
    expect(problem.fix).toContain('qty = 65, which is 1 lot of 65')
    // One unit a lot: a count of lots and a count of units are the same.
    done(await run(aJob(script)))
  })

  it('says which capital and which size the strategy declares instead', async () => {
    const found = problems(await run(aJob(BUY_AND_HOLD, { capital: 500_000, size: 20 })))
    expect(found.map((one) => one.fix)).toEqual([
      'Write capital = 500000 in strategy(...).',
      'Write qty = 20 in strategy(...), or read the size with input(20, "Size").',
    ])
  })

  it('notices a Capital input that is not the capital', async () => {
    const script = `c = input(5, "Capital")\n${BUY_AND_HOLD}plot(c, "c")\n`
    const [problem] = problems(await run(aJob(script, { capital: 700_000 })))
    expect(problem.message).toContain('it ran with 100000')
  })

  it('notices trades on the bars that only warm up', async () => {
    const script = `tradeFrom = input(0, "Trade from")\n${BUY_AND_HOLD}plot(tradeFrom, "t")\n`
    const [problem] = problems(await run(aJob(script)))
    expect(problem.message).toContain('1 of its trades opened before the start date')
    expect(problem.fix).toContain('time >= tradeFrom')
  })

  it('carries what the engine refuses in its own words', async () => {
    const script = BUY_AND_HOLD.replace('qty = 10', 'qty = 10, qtyType = "cash"')
    const [problem] = problems(await run(aJob(script)))
    expect(problem.message).toMatch(/^OS\d{4}: /)
  })
})

describe('a strategy that runs', () => {
  const INPUTS =
    'tradeFrom = input(0, "Trade from")\nunits = input(1, "Size")\n' +
    'strategy("S", capital = input(1000, "Capital"), product = "overnight")\n' +
    'if pos.isFlat and time >= tradeFrom\n    buy(qty = units, tag = "Up")\n'

  it('gets the capital, the size and the first day through its inputs', async () => {
    const bars = answers()
    const out = done(await run(aJob(INPUTS, { capital: 250_000, size: 7 }), bars))
    expect(out.inputs).toEqual([
      { name: 'Trade from', value: (FIRST + 3 * DAY) * 1000 },
      { name: 'Size', value: 7 },
      { name: 'Capital', value: 250_000 },
    ])
    expect(out.warm).toBe(true)
    expect(out.trades[0].slice(0, 5)).toEqual([(FIRST + 4 * DAY) * 1000, null, 'long', 7, 107])
    // Seven days were asked for, and the three before them are no part of it.
    expect(out.equity.map((point) => point[0])).toEqual(
      ROWS.slice(3).map((row) => row.timestamp * 1000)
    )
    expect(bars).toHaveBeenCalledWith(expect.anything(), true, true)
  })

  it('asks for no earlier bars without the first day as an input, and says so', async () => {
    const bars = answers()
    const out = done(await run(aJob(BUY_AND_HOLD), bars))
    expect(out.warm).toBe(false)
    expect(bars).toHaveBeenCalledWith(expect.anything(), true, false)
  })

  const line = (rate: number) => ({
    name: 'stt',
    base: 'turnover' as const,
    side: 'both' as const,
    rate,
    min: null,
    max: null,
    of: [],
  })
  const charges = { currency: 'INR', digits: 2, intraday: [line(0.001)], delivery: [line(0.01)] }

  it('pays the charges of how it holds its position, and keeps its own slippage', async () => {
    const overnight = done(await run(aJob(BUY_AND_HOLD, { charges })))
    // 10 units at the second bar's open, 101: 1010 at one percent.
    expect(overnight.charges).toBe('rate_card')
    expect(overnight.trades[0][7]).toBeCloseTo(10.1)
    const intraday = BUY_AND_HOLD.replace('"overnight"', '"intraday", slippage = 2')
    const day = done(await run(aJob(intraday, { charges })))
    expect(day.trades[0][4]).toBeCloseTo(101.1)
    expect(day.trades[0][7]).toBeCloseTo(1.01)
  })

  it('keeps the commission it declares, also through an input', async () => {
    for (const commission of ['3', 'input(3, "Commission")']) {
      const own = BUY_AND_HOLD.replace('qty = 10', `qty = 10, commission = ${commission}`)
      const out = done(await run(aJob(own, { charges })))
      expect(out.charges).toBe('declared')
      expect(out.trades[0][7]).toBe(3)
    }
  })

  it('answers the last lines it printed, and none of a strategy with a loop', async () => {
    const out = done(await run(aJob(`${BUY_AND_HOLD}print(close)\n`)))
    expect(out.printed).toEqual(CLOSES.map(String))
    const loops = `${BUY_AND_HOLD}for i = 1 to 3\n    print(i)\n`
    expect(done(await run(aJob(loops))).printed).toEqual([])
  })

  it('stops on the bar a strategy fails on and says which line', async () => {
    const twice = `${DECLARED}\nif bar.index < 3\n    buy(tag = "Up")\n`
    const result = await run(aJob(twice))
    expect(result).toMatchObject({ outcome: 'stopped', stop: { code: 'OS7008', line: 4 } })
  })

  it('does not run with another series it reads left empty', async () => {
    const bars = vi.fn(async (_query: unknown, own: boolean) =>
      own ? { status: 'success', data: ROWS } : { status: 'error', message: 'no' }
    ) as unknown as JobBars
    const script = `${BUY_AND_HOLD}x = req.symbol("INFY", "1D", close)\nplot(x, "x")\n`
    expect(await run(aJob(script), bars)).toEqual({
      outcome: 'no_data',
      message: 'No bars of INFY on NSE (D), which the strategy reads.',
    })
    done(await run(aJob(script)))
  })

  it('says why there are no bars', async () => {
    const bars = vi.fn(async () => ({ status: 'error', message: 'No bars for SBIN.' }))
    expect(await run(aJob(BUY_AND_HOLD), bars)).toEqual({
      outcome: 'no_data',
      message: 'No bars for SBIN.',
    })
    expect(await run(aJob(BUY_AND_HOLD), answers([]))).toMatchObject({ outcome: 'no_data' })
  })

  it('carries a bounded number of trades', async () => {
    const trade = { index: 1, openedAt: FIRST * 1000, isOpen: true }
    const many = vi.fn(async () => ({
      ok: true as const,
      ranMs: 1,
      stopped: null,
      report: {
        summary: { capital: 100_000 },
        trades: Array.from({ length: MAX_TRADES + 1 }, () => trade),
        equity: [],
        markers: [],
      },
    }))
    const result = await runJob(aJob(BUY_AND_HOLD), { bars: answers() }, many)
    expect(problems(result)[0].message).toContain('more than 50000 trades')
  })
})
