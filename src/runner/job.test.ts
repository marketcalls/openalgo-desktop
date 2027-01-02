import { describe, expect, it, vi } from 'vitest'
import { foldBacktest } from '@/lib/trading/backtestFold'
import type { BacktestJob } from './backtest'
import { answerJob } from './job'
import { jobChannel } from './jobChannel'

const DAY = 86_400
const ROWS = Array.from({ length: 4 }, (_, i) => ({
  timestamp: 1_767_571_200 + i * DAY,
  open: 100 + i,
  high: 101 + i,
  low: 99 + i,
  close: 100 + i,
  volume: 10,
}))

const JOB: BacktestJob = {
  script: 'version 1\nstrategy("S", capital = 100000, qty = 10)\nif bar.index == 1\n    buy()\n',
  symbol: 'SBIN',
  exchange: 'NSE',
  interval: 'D',
  from: 0,
  to: 4_102_444_800_000,
  capital: 100_000,
  size: null,
  facts: null,
  charges: null,
}

/** The app's four routes, and what was asked of them. */
function app(spec: unknown) {
  const seen: [string, RequestInit][] = []
  const fetcher = vi.fn(async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const url = String(input)
    seen.push([url, init])
    const body = url.endsWith('/spec') ? spec : { status: 'success', data: ROWS }
    return new Response(JSON.stringify(body), { status: 200 })
  })
  return { seen, fetcher }
}

describe('a script job', () => {
  it('asks only for itself, with its secret and without the session', async () => {
    const { seen, fetcher } = app({ status: 'success', kind: 'backtest', job: JOB })
    await answerJob(jobChannel('job 1', 'secret', fetcher), foldBacktest)
    expect(seen.map(([url, init]) => `${init.method} ${url}`)).toEqual([
      'GET /openscript/job/host/job%201/spec',
      'GET /openscript/job/host/job%201/bars?warm=0',
      'POST /openscript/job/host/job%201/result',
    ])
    for (const [, init] of seen) {
      expect(init.headers).toMatchObject({ 'X-Runner-Token': 'secret' })
      expect(init.credentials).toBe('omit')
    }
    const said = JSON.parse(String(seen[2][1].body))
    expect(said).toMatchObject({ answer: { outcome: 'done', title: 'S' } })
  })

  it('names another series whole, so the app can look it up', async () => {
    const { seen, fetcher } = app({})
    await jobChannel('j', 't', fetcher).bars(
      { symbol: 'M&M', exchange: 'NSE', interval: '1h', start_date: '', end_date: '' },
      false,
      true
    )
    expect(seen.map(([url]) => url)).toEqual([
      '/openscript/job/host/j/bars?warm=1&symbol=M%26M&exchange=NSE&interval=1h',
    ])
  })

  it.each([
    ['is not running any more', { status: 'error', message: 'gone' }],
    ['is of a kind nobody knows', { status: 'success', kind: 'toString', job: JOB }],
    ['cannot be read', { status: 'success', kind: 'backtest', job: null }],
  ])('says that it failed where it %s, so the app does not wait', async (_why, spec) => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => undefined)
    const { seen, fetcher } = app(spec)
    await answerJob(jobChannel('j', 't', fetcher), foldBacktest)
    const [url, init] = seen[seen.length - 1]
    expect(url).toBe('/openscript/job/host/j/result')
    expect(JSON.parse(String(init.body))).toEqual({ stopped: 'failed' })
    said.mockRestore()
  })
})
