/**
 * Desktop: the strategies openalgo-script 0.9.0 takes without a word and backtests
 * wrongly, refused before a figure of them is shown.
 *
 * The compiler accepts each of these and the simulated venue does something else
 * than the script says, so the run ends with a report that looks like any other
 * and is wrong. A wrong figure with a note beside it is still a figure somebody
 * acts on, so there is none: the trader is told why and what to write instead.
 * Both ways into the engine ask here, the Backtest panel and the Agent's
 * `run_backtest`, through `runProgram`.
 *
 * Everything is read from the compiled program, never from the script's text, so
 * a comment or a name cannot trip it. `backtestFaults.test.ts` shows each fault in
 * the package itself: when a version carries one out, its test fails, and then the
 * refusal goes.
 */

import type { RunInstrument } from './backtestWorkerProtocol'

/** Why a strategy is not backtested, and what to write in its place. */
export interface Fault {
  message: string
  fix: string
}

/** What each order of a run's record says it asked for and got. */
interface RecordedOrder {
  side?: unknown
  type?: unknown
  trigger?: unknown
  qty?: unknown
  qtyType?: unknown
  filledQty?: unknown
  avgFillPrice?: unknown
  status?: unknown
}

type Values = Readonly<Record<string, unknown>>

const WRONG = 'so its figures would be wrong.'

/** The calls whose stop and target the venue keeps and never fills. */
const BRACKETS = ['exit', 'order.bracket']

/** What the program calls, by the number its instructions use. */
function calledNames(program: unknown): string[] {
  const held = (program as { lib?: { functions?: unknown } } | null)?.lib?.functions
  if (!Array.isArray(held)) return []
  return held.map((one) => String((one as { name?: unknown } | null)?.name ?? ''))
}

/** The plain value of a constant or a default, which the program writes as `[kind, value]`. */
const plain = (tagged: unknown): unknown => (Array.isArray(tagged) ? tagged[1] : tagged)

/**
 * One option of `strategy(...)` as this run has it: written in the script, or an
 * input's, and then what the run gives the input or its default.
 */
export function declaredOption(program: unknown, name: string, inputs: Values): unknown {
  const held = (program as { meta?: { strategy?: Record<string, unknown> } } | null)?.meta
    ?.strategy?.[name]
  const key = (held as { input?: unknown } | null | undefined)?.input
  if (typeof key !== 'string') return held
  if (key in inputs) return inputs[key]
  const declared = (program as { inputs?: { key?: unknown; default?: unknown }[] }).inputs
  return plain(declared?.find((one) => one.key === key)?.default)
}

/** Every list of instructions in the program: the file's own and each function's. */
function* codeOf(program: unknown): Generator<unknown[]> {
  const held = program as { code?: unknown; functions?: unknown } | null
  if (Array.isArray(held?.code)) yield held.code
  if (!Array.isArray(held?.functions)) return
  for (const one of held.functions) yield* codeOf(one)
}

/** A call in the program, with the arguments the script wrote, or null where they cannot be read. */
interface Call {
  name: string
  given: readonly string[] | null
}

/**
 * Every library call the program makes, wherever it stands.
 *
 * The last thing an order call is given is the names of the arguments the script
 * wrote, which is how the engine tells an argument left out from an absent one.
 */
function* callsIn(program: unknown): Generator<Call> {
  const names = calledNames(program)
  const constants = (program as { consts?: unknown[] } | null)?.consts ?? []
  for (const code of codeOf(program)) {
    for (const [at, step] of code.entries()) {
      if (!Array.isArray(step) || step[0] !== 'CALL_LIB') continue
      const before = code[at - 1]
      const last =
        Array.isArray(before) && before[0] === 'CONST' ? plain(constants[Number(before[1])]) : null
      const given = typeof last === 'string' ? last.split(' ') : null
      yield { name: names[Number(step[1])] ?? '', given }
    }
  }
}

/**
 * Whether a call closes a position with a quantity the engine works out.
 *
 * That quantity is in units, and the venue reads it in the declaration's lots.
 * `order.reverse` always closes this way, `close` only where the script states no
 * `qty`. A call whose arguments cannot be read counts as one that does it.
 */
function closesInUnits(program: unknown): boolean {
  return [...callsIn(program)].some(
    ({ name, given }) =>
      name === 'order.reverse' || (name === 'close' && !(given?.includes('qty') ?? false))
  )
}

/** The two arguments of each call that together make a stop limit order. */
const STOP_LIMIT: Readonly<Record<string, readonly [string, string]>> = {
  buy: ['limit', 'stop'],
  sell: ['limit', 'stop'],
  'order.place': ['price', 'trigger'],
}

/** Whether a call asks for a stop and a limit in one order. */
function sendsStopLimit(program: unknown): boolean {
  return [...callsIn(program)].some(({ name, given }) => {
    const pair = Object.hasOwn(STOP_LIMIT, name) ? STOP_LIMIT[name] : undefined
    return pair !== undefined && (given === null || pair.every((one) => given.includes(one)))
  })
}

/**
 * The words an option of `strategy(...)` may have, where the compiler cannot look.
 *
 * It refuses another word written in the script and takes one that comes from an
 * input; the engine then charges per trade, fills at the next open or leaves the
 * product out, and says nothing. Another `qtyType` the engine refuses itself.
 */
const OPTION_WORDS: Readonly<Record<string, readonly string[]>> = {
  commissionType: ['perTrade', 'perUnit', 'percent'],
  fillOn: ['nextOpen', 'close'],
  product: ['intraday', 'overnight'],
}

function wrongWords(program: unknown, inputs: Values): Fault[] {
  return Object.entries(OPTION_WORDS).flatMap(([name, words]) => {
    const value = declaredOption(program, name, inputs)
    if (value === undefined || words.includes(String(value))) return []
    return [
      {
        message: `${name} is "${String(value)}", which the backtest engine does not know and passes over, ${WRONG}`,
        fix: `Use one of: ${words.join(', ')}.`,
      },
    ]
  })
}

const minutesOf = (clock: string): number => {
  const [hours, minutes] = clock.split(':').map(Number)
  return hours * 60 + minutes
}
const clockOf = (minutes: number): string =>
  `${String(Math.floor(minutes / 60)).padStart(2, '0')}${String(minutes % 60).padStart(2, '0')}`

/**
 * The part of the day a strategy may hold a position in, as `session.isIn` takes
 * it. A close decided on one bar fills at the open of the next, so the window ends
 * two bars before the session does.
 */
function windowFor(instrument: RunInstrument): string {
  const { start, end } = instrument.session ?? { start: '09:15', end: '15:30' }
  const found = /^(\d+)([mh])$/.exec(instrument.interval ?? '')
  const bar = found === null ? 5 : Number(found[1]) * (found[2] === 'h' ? 60 : 1)
  const last = Math.max(minutesOf(start) + bar, minutesOf(end) - 2 * bar)
  return `${start.replace(':', '')}-${clockOf(last)}`
}

/** What would make this strategy's backtest wrong, found before it runs. */
export function faultsIn(program: unknown, inputs: Values, instrument: RunInstrument): Fault[] {
  const faults: Fault[] = []
  const names = calledNames(program)
  if (BRACKETS.some((name) => names.includes(name))) {
    faults.push({
      message: `This strategy sets a stop or a target with exit() or order.bracket(). The backtest engine never fills those, ${WRONG}`,
      fix: 'Check the stop and the target on every bar and close on them, for example: if pos.isLong and (close <= pos.avgPrice - 5 or close >= pos.avgPrice + 10), with close() on the next line.',
    })
  }
  if (declaredOption(program, 'closeOnSessionEnd', inputs) === true) {
    faults.push({
      message: `closeOnSessionEnd = true does nothing in a backtest: a position stays open overnight, ${WRONG}`,
      fix: `Take it out, open positions only while session.isIn("${windowFor(instrument)}"), and close on: if not session.isIn("${windowFor(instrument)}"), with close() on the next line.`,
    })
  }
  if (sendsStopLimit(program)) {
    faults.push({
      message: `This strategy sends a stop and a limit in one order. The backtest engine fills such an order at the bar's open, before the price has reached the stop, ${WRONG}`,
      fix: 'Send the stop alone: it fills at the stop price, or at the open where the bar opens beyond it.',
    })
  }
  return [...faults, ...wrongWords(program, inputs)]
}

/** What counting in lots would make wrong, once the lot size is known. */
export function lotFaultIn(program: unknown, inputs: Values, lot: number): Fault | null {
  if (lot === 1 || declaredOption(program, 'qtyType', inputs) !== 'lots') return null
  return closesInUnits(program) ? lotFault(program, inputs, lot) : null
}

function lotFault(program: unknown, inputs: Values, lot: number): Fault {
  const lots = declaredOption(program, 'qty', inputs)
  const count = typeof lots === 'number' && lots > 0 ? lots : 1
  return {
    message: `This strategy counts in lots, and the backtest engine closes such a position with the wrong quantity, ${WRONG}`,
    fix: `Count in units: write qtyType = "units" and qty = ${count * lot}, which is ${count} ${count === 1 ? 'lot' : 'lots'} of ${lot}.`,
  }
}

/** Everything that would make a compiled strategy's run wrong, for a caller that
 * knows the lot size before it reads any bars. */
export function allFaultsIn(
  program: unknown,
  inputs: Values,
  instrument: RunInstrument,
  lot: number
): Fault[] {
  const lots = lotFaultIn(program, inputs, lot)
  return [...faultsIn(program, inputs, instrument), ...(lots === null ? [] : [lots])]
}

/**
 * Whether an order of the run was filled with another quantity than it asked for.
 *
 * The second net, over what the run did rather than what the script says: a
 * quantity stated as absent, or a way of closing nobody thought of here.
 */
export function filledOtherwise(orders: unknown, lot: number): boolean {
  if (!Array.isArray(orders)) return false
  return (orders as RecordedOrder[]).some((one) => {
    if (one.status !== 'filled' || typeof one.qty !== 'number') return false
    const wanted = one.qtyType === 'lots' ? one.qty * lot : one.qty
    return typeof one.filledQty === 'number' && Math.abs(one.filledQty - wanted) > 1e-9
  })
}

/** Whether a stop limit order was filled at a better price than its stop allows. */
export function filledBeforeStop(orders: unknown): boolean {
  if (!Array.isArray(orders)) return false
  return (orders as RecordedOrder[]).some(({ type, side, trigger, avgFillPrice: price }) => {
    if (type !== 'stopLimit' || typeof trigger !== 'number' || typeof price !== 'number')
      return false
    return side === 'buy' ? price < trigger : price > trigger
  })
}

/** One trade of a report, in the fields this reads. */
interface ReportedTrade {
  side?: unknown
  openedOnBar?: unknown
  closedOnBar?: unknown
}

/**
 * Whether the report holds a long and a short trade open at the same time.
 *
 * In lots the engine cannot tell how much of an order that opposes a position
 * closes it, so a `sell` of what is held opens a short trade beside the long one:
 * both stay open in the report, the closed trades are missing and the net profit is
 * nought. A strategy of one instrument holds one side, so this is never right.
 * The trades come in the order they opened.
 */
export function heldBothWays(trades: unknown): boolean {
  if (!Array.isArray(trades)) return false
  const until = { long: Number.NEGATIVE_INFINITY, short: Number.NEGATIVE_INFINITY }
  return (trades as ReportedTrade[]).some((one) => {
    const side = one.side === 'short' ? 'short' : 'long'
    const closes = typeof one.closedOnBar === 'number' ? one.closedOnBar : Number.POSITIVE_INFINITY
    const overlaps = Number(one.openedOnBar) < until[side === 'long' ? 'short' : 'long']
    until[side] = Math.max(until[side], closes)
    return overlaps
  })
}

/** What a finished run shows to be wrong, or null. */
export function wrongIn(
  program: unknown,
  inputs: Values,
  lot: number,
  record: { orders?: unknown; report: { trades?: unknown } }
): string | null {
  const type = declaredOption(program, 'qtyType', inputs)
  const counted = type !== undefined && type !== 'units'
  if (filledOtherwise(record.orders, lot) || (counted && heldBothWays(record.report.trades))) {
    return CLOSED_WRONG
  }
  return filledBeforeStop(record.orders) ? STOPPED_WRONG : null
}

/** Finished runs that are not shown, in words. */
const STOPPED_WRONG =
  'The backtest engine filled a stop limit order before the price had reached its stop, ' +
  `${WRONG} Send the stop alone.`
const CLOSED_WRONG =
  'The backtest engine closed a position of this strategy with the wrong quantity, ' +
  `${WRONG} Write qtyType = "units" in strategy(...), and every qty in units: ` +
  'the lots times the lot size.'

/** A fault as the one sentence or two a trader reads. */
export const inWords = (fault: Fault): string => `${fault.message} ${fault.fix}`
