/**
 * What openalgo-script takes and backtests wrongly, and that nobody is shown a
 * figure of it.
 *
 * The package is the real one. The first part shows each fault in the package
 * itself: **when one of those fails after an update, the engine carries it out
 * now, and its refusal in `backtestFaults.ts` can go.** The second part is the
 * Backtest panel's own run; the Agent's is in `src/runner/backtest.test.ts`. Both
 * ask the same functions.
 */

import { readdirSync, readFileSync } from 'node:fs'
import path from 'node:path'
import {
  backtest,
  canonicalise,
  check,
  DiagnosticBag,
  emit,
  lex,
  parseTokens,
  settingsFor,
  sourceFile,
} from 'openalgo-script'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const post = vi.fn()
vi.mock('@/api/client', () => ({
  apiClient: { post: (...args: unknown[]) => post(...args) },
  fetchCSRFToken: vi.fn(),
}))

const { runBacktest } = await import('./backtestRun')
const { filledBeforeStop, filledOtherwise, heldBothWays } = await import('./backtestFaults')
const { clearInstrumentFacts } = await import('./instrumentFacts')

const BAR = 300
/** 5 January 2026, 09:15 in India. */
const OPEN = 1_767_584_700
const A_DAY = 75

/** Three whole sessions of 5-minute bars that fall by one on every bar. */
const ROWS = Array.from({ length: 3 * A_DAY }, (_, i) => {
  const open = 1000 - i
  const day = Math.floor(i / A_DAY)
  return {
    timestamp: OPEN + day * 86_400 + (i % A_DAY) * BAR,
    open,
    high: open + 0.5,
    low: open - 1.5,
    close: open - 1,
    volume: 10,
  }
})

const SESSION = { start: '09:15', end: '15:30' }

/** What the package makes of a script, with nothing of the app's between. */
function engineRun(body: string, lotSize = 1) {
  const file = sourceFile('a.oscript', `version 1\n${body}`)
  const bag = new DiagnosticBag()
  const { program } = emit(file, check(file, parseTokens(file, lex(file, bag), bag), bag), bag, {})
  // The compiler says nothing at all about any of them.
  expect(bag.ordered()).toEqual([])
  const out = backtest(
    JSON.parse(canonicalise(program)),
    ROWS.map((row) => ({ ...row, time: row.timestamp * 1000, oi: null })),
    settingsFor({
      currency: 'INR',
      symbol: 'AAA',
      exchange: 'NFO',
      tickSize: 0.05,
      lotSize,
      pointValue: 1,
      digits: 2,
    }),
    { instrument: { interval: '5m', timezone: 'Asia/Kolkata', session: SESSION, hasVolume: true } }
  )
  if (!out.ok) throw new Error(out.diagnostic.message)
  return out.record
}

const BUY = 'if bar.index == 3\n    buy(tag = "L")\n'

describe('the package: a refusal stands on each of these', () => {
  it.each([
    'order.bracket("L", loss = 1, profit = 2)',
    'exit("L", loss = 1, profit = 2)',
    'exit("L", stop = close - 1, limit = close + 2)',
  ])('%s closes nothing while the price falls far below the stop', (call) => {
    const { report } = engineRun(`strategy("S", qty = 1)\n${BUY}    ${call}\n`)
    expect(report.trades.map((one) => one.isOpen)).toEqual([true])
  })

  it('closeOnSessionEnd holds a position over two nights', () => {
    const { report } = engineRun(`strategy("S", qty = 1, closeOnSessionEnd = true)\n${BUY}`)
    expect(report.trades.map((one) => one.isOpen)).toEqual([true])
  })

  it.each(['close(tag = "L")', 'close()', 'order.reverse()', 'order.reverse(qty = 1)'])(
    'in lots, %s sells 65 lots for one lot of 65',
    (call) => {
      const { fills } = engineRun(
        `strategy("S", qty = 1, qtyType = "lots")\n${BUY}if bar.index == 6\n    ${call}\n`,
        65
      )
      expect(fills.slice(0, 2).map((one) => one.units)).toEqual([65, 65 * 65])
    }
  )
})

describe('the package: an opposing order in lots', () => {
  it('leaves the trade it closes open, beside one the other way', () => {
    const { report } = engineRun(
      `strategy("S", qty = 2, qtyType = "lots")\n${BUY}if bar.index == 6\n    sell(qty = 2)\n`,
      65
    )
    expect(report.trades.map((one) => [one.side, one.isOpen])).toEqual([
      ['long', true],
      ['short', true],
    ])
  })
})

describe('the package: a stop and a limit in one order', () => {
  it.each([
    'sell(stop = close - 5, limit = close - 9)',
    'order.place("sell", 1, type = "stopLimit", trigger = close - 5, price = close - 9)',
  ])('%s sells at the open, above the stop the price had yet to reach', (call) => {
    const { fills } = engineRun(`strategy("S", qty = 1)\nif bar.index == 3\n    ${call}\n`)
    // Bar 3 closes at 996, so the stop is 991. Bar 7 opens at 993 and is the
    // first to trade as low as 991.5; bar 8 opens at 992 and falls to 990.5.
    expect(fills.map((one) => one.price)).toEqual([992])
  })

  it('a stop alone is filled at the stop', () => {
    const { fills } = engineRun(
      `strategy("S", qty = 1)\nif bar.index == 3\n    sell(stop = close - 5)\n`
    )
    expect(fills.map((one) => one.price)).toEqual([991])
  })
})

describe('the package: a word an input gives', () => {
  const charged = (given: string) =>
    engineRun(
      `strategy("S", qty = 10, commission = 5, commissionType = ${given})\n${BUY}if bar.index == 6\n    close()\n`
    ).report.summary.charges

  it('is passed over where the engine does not know it', () => {
    expect(charged('input("percentage", "Type")')).toBe(charged('"perTrade"'))
    expect(charged('"percent"')).not.toBe(charged('"perTrade"'))
  })
})

/** The Backtest panel's run of a script over the same bars. */
function panelRun(body: string, options: { lot?: number; inputs?: Record<string, unknown> } = {}) {
  clearInstrumentFacts()
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => {
      const instrument = {
        hasVolume: true,
        timezone: 'Asia/Kolkata',
        session: SESSION,
        tickSize: 0.05,
        lotSize: options.lot ?? 1,
      }
      return new Response(JSON.stringify({ status: 'success', instrument }), { status: 200 })
    })
  )
  return runBacktest({
    file: 'a.oscript',
    source: `version 1\n${body}`,
    symbol: 'AAA',
    exchange: 'NFO',
    interval: '5m',
    startDate: '2026-01-05',
    endDate: '2026-01-07',
    apiKey: 'key',
    inputs: options.inputs,
  })
}

beforeEach(() => {
  post.mockReset()
  post.mockResolvedValue({ data: { status: 'success', data: ROWS } })
})

/** Refused with its reason, and with no figure of any kind. */
async function refusal(run: ReturnType<typeof panelRun>) {
  const out = await run
  expect(Object.keys(out).sort()).toEqual(['ok', 'problem'])
  expect(out.ok).toBe(false)
  return out.problem ?? ''
}

describe('stops and targets', () => {
  const STOP = 'order.bracket("L", loss = 1)'

  it.each([
    ['in the script', `${BUY}    ${STOP}\n`],
    ['as exit()', `${BUY}    exit("L", stop = close - 1)\n`],
    ['in a branch that never runs', `${BUY}if bar.index < 0\n    ${STOP}\n`],
    ['in a function', `fn guard(x) =>\n    ${STOP}\n    x\n${BUY}guard(1)\n`],
  ])('are refused %s, before any history is read', async (_where, body) => {
    expect(await refusal(panelRun(`strategy("S", qty = 1)\n${body}`))).toContain(
      'The backtest engine never fills those, so its figures would be wrong.'
    )
    expect(post).not.toHaveBeenCalled()
  })

  it('are not seen in a comment, a name or a text', async () => {
    const body = `// exit() and order.bracket("L", loss = 1)\nexitLevel = 5\nplot(exitLevel, "exit() order.bracket")\n`
    expect(await panelRun(`strategy("S", qty = 1)\n${BUY}${body}`)).toMatchObject({ ok: true })
  })

  it('work as the sentence says to write them', async () => {
    const said = await refusal(panelRun(`strategy("S", qty = 1)\n${BUY}    ${STOP}\n`))
    const rule = /for example: (if .*), with close\(\)/.exec(said)?.[1]
    const out = await panelRun(`strategy("S", qty = 1)\n${BUY}${rule}\n    close()\n`)
    // Bought at the open of bar 4, 996. Bar 8 closes at 991, 5 below, and the
    // next bar opens there.
    expect(out.trades).toHaveLength(1)
    expect(out.trades?.[0]).toMatchObject({ entryPrice: 996, exitPrice: 991, isOpen: false })
  })
})

describe('closing at the end of the session', () => {
  const daily = (rest: string) =>
    `strategy("S", qty = 1${rest})\nif bar.index % 75 == 3\n    buy(tag = "L")\n`

  it('is refused where the script or an input turns it on', async () => {
    const why = 'closeOnSessionEnd = true does nothing in a backtest'
    expect(await refusal(panelRun(daily(', closeOnSessionEnd = true')))).toContain(why)
    const asked = daily(', closeOnSessionEnd = input(false, "Flat")')
    expect(await refusal(panelRun(asked, { inputs: { Flat: true } }))).toContain(why)
    expect(post).not.toHaveBeenCalled()
  })

  it('is no reason where it is off', async () => {
    const once = `strategy("S", qty = 1, closeOnSessionEnd = false)\n${BUY}`
    expect(await panelRun(once)).toMatchObject({ ok: true })
    const asked = `strategy("S", qty = 1, closeOnSessionEnd = input(true, "Flat"))\n${BUY}`
    expect(await panelRun(asked, { inputs: { Flat: false } })).toMatchObject({ ok: true })
  })

  it('works as the sentence says to write it', async () => {
    const said = await refusal(panelRun(daily(', closeOnSessionEnd = true')))
    const rule = /close on: (if .*), with close\(\)/.exec(said)?.[1]
    const out = await panelRun(`${daily('')}${rule}\n    close()\n`)
    expect(out.trades).toHaveLength(3)
    for (const [day, trade] of (out.trades ?? []).entries()) {
      // The last bar of the same day, which opens at 15:25.
      expect(trade.closedAt).toBe((OPEN + day * 86_400 + 74 * BAR) * 1000)
    }
  })
})

describe('a stop and a limit in one order', () => {
  const sent = (call: string) => `strategy("S", qty = 1)\nif bar.index == 3\n    ${call}\n`

  it.each([
    'buy(limit = close + 9, stop = close + 5)',
    'sell(1, close - 9, close - 5)',
    'order.place("sell", 1, type = "stopLimit", trigger = close - 5, price = close - 9)',
  ])('is refused as %s, before any history is read', async (call) => {
    expect(await refusal(panelRun(sent(call)))).toContain('before the price has reached the stop')
    expect(post).not.toHaveBeenCalled()
  })

  it.each([
    'sell(stop = close - 5)',
    'sell(limit = close + 5)',
    'order.place("sell", 1, type = "stop", trigger = close - 5)',
  ])('is no reason where one is sent: %s', async (call) => {
    expect(await panelRun(sent(call))).toMatchObject({ ok: true })
  })
})

describe('an option an input gives', () => {
  const typed = (name: string, word: string) =>
    `strategy("S", qty = 1, ${name} = input("${word}", "Word"))\n${BUY}`

  it.each(['commissionType', 'fillOn', 'product'])(
    'is refused in %s for a word nobody knows',
    async (name) => {
      expect(await refusal(panelRun(typed(name, 'percentage')))).toContain(
        `${name} is "percentage", which the backtest engine does not know`
      )
    }
  )

  it('is no reason where the word is one of them', async () => {
    const script = typed('commissionType', 'percentage')
    expect(await panelRun(script, { inputs: { Word: 'percent' } })).toMatchObject({ ok: true })
  })
})

describe('the OpenScript skill', () => {
  const folder = path.resolve(__dirname, '../../../.claude/skills/openscript/examples')
  const example = (name: string) =>
    readFileSync(path.join(folder, name), 'utf8').replace(/^version 1\n/, '')
  const dayOf = (at: unknown) => Math.floor((Number(at) / 1000 - OPEN) / 86_400)

  it('teaches no strategy that is refused', async () => {
    const strategies = readdirSync(folder).filter((name) => /^strategy\(/m.test(example(name)))
    expect(strategies.length).toBeGreaterThanOrEqual(5)
    for (const name of strategies) {
      expect(await panelRun(example(name), { lot: 65 }), name).toMatchObject({ ok: true })
    }
  })

  it('closes its stop and its target where they say', async () => {
    // Flat for 30 bars with a range of 2, a break to 104, and then the way down
    // or up. Two ATRs below what was paid and three above it.
    const run = async (step: number) => {
      const closes = Array.from({ length: 60 }, (_, i) => (i < 30 ? 100 : 104 + (i - 30) * step))
      const data = closes.map((close, i) => {
        const open = i === 0 ? 100 : closes[i - 1]
        return {
          timestamp: OPEN + i * BAR,
          open,
          high: Math.max(open, close) + 1,
          low: Math.min(open, close) - 1,
          close,
          volume: 10,
        }
      })
      post.mockResolvedValue({ data: { status: 'success', data } })
      const out = await panelRun(example('stop-and-target.oscript'))
      return out.trades?.[0]
    }
    expect(await run(-1)).toMatchObject({ side: 'long', isOpen: false, entryPrice: 104 })
    expect(Number((await run(-1))?.exitPrice)).toBeLessThan(104)
    expect(await run(1)).toMatchObject({ side: 'long', isOpen: false, entryPrice: 104 })
    expect(Number((await run(1))?.exitPrice)).toBeGreaterThan(104)
  })

  it('is flat by the close in its intraday example, and not on the last bar', async () => {
    // A wave, so that the averages cross several times a day.
    const data = ROWS.map((row, i) => {
      const price = (at: number) => 1000 + 20 * Math.sin(at / 6)
      const [open, close] = [price(i), price(i + 1)]
      return { ...row, open, close, high: Math.max(open, close), low: Math.min(open, close) }
    })
    post.mockResolvedValue({ data: { status: 'success', data } })
    const held = (out: Awaited<ReturnType<typeof panelRun>>) =>
      (out.trades ?? []).filter((one) => one.isOpen || dayOf(one.closedAt) > dayOf(one.openedAt))
    const script = example('intraday-session.oscript')
    const out = await panelRun(script)
    expect(out.trades?.length).toBeGreaterThan(5)
    expect(held(out)).toEqual([])
    // What the page warns of: the same file, closing on the session's last bar.
    const late = script.replace('if not session.isIn(holding)', 'if session.isLastBar')
    expect(held(await panelRun(late)).length).toBeGreaterThan(0)
  })
})

describe('a finished run', () => {
  const order = { status: 'filled', qty: 2, qtyType: 'lots', filledQty: 130 }

  it('is wrong where an order was filled with another quantity than it asked for', () => {
    expect(filledOtherwise([order], 65)).toBe(false)
    expect(filledOtherwise([{ ...order, filledQty: 8450, qty: 130, qtyType: 'units' }], 65)).toBe(
      true
    )
    expect(filledOtherwise([{ ...order, status: 'working', filledQty: 0 }], 65)).toBe(false)
  })

  it('is wrong where a stop limit order was filled before its stop', () => {
    const stop = { type: 'stopLimit', side: 'buy', trigger: 108, avgFillPrice: 108 }
    expect(filledBeforeStop([stop, { ...stop, avgFillPrice: 110 }])).toBe(false)
    expect(filledBeforeStop([{ ...stop, avgFillPrice: 106.5 }])).toBe(true)
    expect(filledBeforeStop([{ ...stop, side: 'sell', avgFillPrice: 109 }])).toBe(true)
    expect(filledBeforeStop([{ ...stop, type: 'limit', avgFillPrice: 106.5 }])).toBe(false)
  })

  it('is wrong where it was long and short at once', () => {
    const long = { side: 'long', openedOnBar: 1, closedOnBar: 5 }
    expect(heldBothWays([long, { side: 'short', openedOnBar: 5, closedOnBar: null }])).toBe(false)
    expect(heldBothWays([long, { side: 'short', openedOnBar: 4, closedOnBar: 6 }])).toBe(true)
    expect(
      heldBothWays([
        { ...long, closedOnBar: null },
        { ...long, openedOnBar: 2 },
      ])
    ).toBe(false)
  })
})

describe('counting in lots', () => {
  const lots = (rest: string) => `strategy("S", qty = 2, qtyType = "lots")\n${BUY}${rest}`
  const later = (call: string) => lots(`if bar.index == 6\n    ${call}\n`)
  const units = (out: Awaited<ReturnType<typeof panelRun>>) =>
    out.trades?.map((one) => [one.units, one.isOpen])

  it.each(['close()', 'close(tag = "L")', 'order.reverse()', 'order.reverse(qty = 1)'])(
    'is refused where %s closes the position',
    async (call) => {
      const said = await refusal(panelRun(later(call), { lot: 65 }))
      expect(said).toContain('the backtest engine closes such a position with the wrong quantity')
      expect(said).toContain('qtyType = "units" and qty = 130, which is 2 lots of 65')
    }
  )

  it('is refused where a function closes it', async () => {
    const body = lots('fn flat(x) =>\n    close()\n    x\nif bar.index == 6\n    flat(1)\n')
    expect(await refusal(panelRun(body, { lot: 65 }))).toContain('with the wrong quantity')
  })

  it('runs where nothing comes out wrong', async () => {
    expect(units(await panelRun(lots(''), { lot: 65 }))).toEqual([[130, true]])
    expect(units(await panelRun(later('close(qty = 2)'), { lot: 65 }))).toEqual([[130, false]])
    // One unit a lot: both counts are the same.
    expect(units(await panelRun(later('close()')))).toEqual([[2, false]])
  })

  it.each([1, 65])(
    'shows nothing where a sell stands in for the close, in lots of %i',
    async (lot) => {
      // The program does not say that this order closes one, the run does: the
      // report would hold a long and a short trade, both open for ever.
      const said = await refusal(panelRun(later('sell(qty = 2)'), { lot }))
      expect(said).toContain('closed a position of this strategy with the wrong quantity')
      const told = later('sell(qty = 130)').replace('2, qtyType = "lots"', '130, qtyType = "units"')
      expect(units(await panelRun(told, { lot }))).toEqual([[130, false]])
    }
  )

  it('works as the sentence says to write it', async () => {
    const said = await refusal(panelRun(later('close()'), { lot: 65 }))
    const [type, qty] = [/qtyType = "\w+"/.exec(said)?.[0], /qty = \d+/.exec(said)?.[0]]
    const told = later('close()').replace('qty = 2, qtyType = "lots"', `${qty}, ${type}`)
    expect(units(await panelRun(told, { lot: 65 }))).toEqual([[130, false]])
  })
})
