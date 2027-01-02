/**
 * Desktop: one backtest the Agent asked for (`run_backtest`), from its job to
 * its result.
 *
 * **There is one backtest engine.** The script is compiled by the same
 * `compileSource` as the editor's, and run by the same `runProgram` as the chart's
 * Backtest panel, over the same contract, instrument facts and bar conversion.
 * What is here is what a job adds: the inputs the app fills, the charges, and what
 * goes back.
 *
 * It runs in a hidden window of its own on the desktop and in QuickJS inside the
 * server build, so nothing here touches a DOM, `location` or a browser's own fetch.
 */

import type { ChargeLine, ChargeSchedule } from 'openalgo-script'
import { allFaultsIn, declaredOption } from '@/lib/trading/backtestFaults'
import {
  type DeclaredSettings,
  declaredOf,
  defaultValueOf,
  type InputDeclaration,
  type InputValue,
  inputsOf,
} from '@/lib/trading/backtestInputs'
import {
  type BacktestOutcome,
  contractFromFacts,
  type HistoryAnswer,
  type HistoryQuery,
  type RunVia,
  runInstrumentFrom,
  runProgram,
} from '@/lib/trading/backtestRun'
import type { RunStop } from '@/lib/trading/backtestWorkerProtocol'
import { factsIn } from '@/lib/trading/instrumentFacts'
import { compileSource } from '@/lib/trading/openscriptFiles'

/** What the app asks for (`agent/backtest/job.rs`, `Order::to_json`). */
export interface BacktestJob {
  script: string
  symbol: string
  exchange: string
  interval: string
  /** The first and the last moment of the days asked for, in milliseconds. */
  from: number
  to: number
  capital: number
  /** What one order trades, in the strategy's own unit; null when not stated. */
  size: number | null
  /** The answer of `/openscript/instrument` for this symbol. */
  facts: unknown
  /** The rate card's lines by product; null when the run is to cost nothing. */
  charges: RateCard | null
}

/** The app's charges for this instrument, for each way a position is held. */
export interface RateCard {
  currency: string
  digits: number
  intraday: readonly ChargeLine[]
  delivery: readonly ChargeLine[]
}

/** Something about the code the Agent can put right, with its line where it has one. */
export interface CodeProblem {
  message: string
  line?: number
  column?: number
  code?: string
  fix?: string
  source?: string
}

/** One trade: opened, closed, side, units, entry and exit price, profit before
 * charges, charges, profit after them, the tag it opened and closed under. */
export type TradeRow = [
  number,
  number | null,
  string,
  number,
  number,
  number | null,
  number | null,
  number,
  number | null,
  string,
  string | null,
]

/** One bar: its time, the account's worth, what is invested, the fall from the peak. */
export type EquityRow = [number, number, number, number]

/** What a run that reached its last bar answers. */
export interface DoneResult {
  outcome: 'done'
  title: string
  declared: DeclaredSettings | null
  /** Every input the script has, with the value it ran with. */
  inputs: { name: string; value: InputValue | null }[]
  /** Whose charges the fills paid. */
  charges: 'rate_card' | 'declared' | 'none'
  /** Whether the strategy had earlier bars to begin with. */
  warm: boolean
  /** Whether the tick size or the lot size was not known and stood in for. */
  assumed: boolean
  lot: number
  summary: Record<string, unknown>
  trades: TradeRow[]
  equity: EquityRow[]
  printed: string[]
}

/** What a job comes to. */
export type JobResult =
  | DoneResult
  /** The code is wrong: nothing ran, or what ran is not what was asked for. */
  | { outcome: 'code'; problems: CodeProblem[] }
  /** The script failed on a bar. */
  | { outcome: 'stopped'; stop: RunStop; printed: string[] }
  | { outcome: 'no_data'; message: string }
  /** It could not be run, and nothing in the code would change that. */
  | { outcome: 'failed'; message: string }

/** The bars of the strategy's own instrument, or of another series it reads;
 * `warm` asks for the bars before the first day as well. */
export type JobBars = (query: HistoryQuery, own: boolean, warm: boolean) => Promise<HistoryAnswer>

/** The names of the inputs the app fills, as the skill teaches them. */
export const CAPITAL_INPUT = 'Capital'
export const SIZE_INPUT = 'Size'
export const TRADE_FROM_INPUT = 'Trade from'

/** The most trades a result carries (`agent/backtest/job.rs`, `MAX_TRADES`). */
export const MAX_TRADES = 50_000

/** The file name the compiler is told, which its messages never show. */
const FILE = 'backtest.oscript'

const TRADE_FROM_LINE = `tradeFrom = input(0, "${TRADE_FROM_INPUT}")`

const number = (value: unknown): number => (typeof value === 'number' ? value : 0)

function inputNamed(
  declarations: readonly InputDeclaration[],
  name: string
): InputDeclaration | undefined {
  const wanted = name.toLowerCase()
  return declarations.find((one) => one.label.trim().toLowerCase() === wanted)
}

/** A number of the declaration, as this run has it. */
const declaredNumber = (program: unknown, name: string, inputs: Record<string, InputValue>) =>
  number(declaredOption(program, name, inputs))

/** The inputs the app fills, and what the code has to change for the rest. */
interface Filled {
  inputs: Record<string, InputValue>
  warm: boolean
  problems: CodeProblem[]
}

/**
 * The capital, the size and the first day, given to the strategy.
 *
 * An input of that name takes the value. Without one the strategy's own
 * declaration has to say the same, or the card would name a capital the run never
 * had.
 */
function fill(
  job: BacktestJob,
  declared: DeclaredSettings | null,
  declarations: readonly InputDeclaration[]
): Filled {
  const inputs: Record<string, InputValue> = {}
  const problems: CodeProblem[] = []
  const capital = inputNamed(declarations, CAPITAL_INPUT)
  if (capital !== undefined) {
    inputs[capital.key] = job.capital
  } else if (declared !== null && declared.capital !== job.capital) {
    problems.push({
      message: `You asked for a capital of ${job.capital}, and the strategy declares ${declared.capital}.`,
      fix: `Write capital = ${job.capital} in strategy(...).`,
    })
  }
  if (job.size !== null) {
    const size = inputNamed(declarations, SIZE_INPUT)
    if (size !== undefined) {
      inputs[size.key] = job.size
    } else if (declared !== null && declared.qty !== job.size) {
      problems.push({
        message: `You asked for a size of ${job.size}, and the strategy declares qty = ${declared.qty}.`,
        fix: `Write qty = ${job.size} in strategy(...), or read the size with input(${job.size}, "${SIZE_INPUT}").`,
      })
    }
  }
  const tradeFrom = inputNamed(declarations, TRADE_FROM_INPUT)
  if (tradeFrom !== undefined) inputs[tradeFrom.key] = job.from
  return { inputs, warm: tradeFrom !== undefined, problems }
}

/** The app's charges as the engine takes them, with the slippage the script declares. */
function scheduleFor(card: RateCard, product: string, slippageTicks: number): ChargeSchedule {
  return {
    currency: card.currency,
    digits: card.digits,
    slippageTicks,
    lines: product === 'overnight' ? card.delivery : card.intraday,
    source: 'supplied',
  }
}

const numberOrNull = (value: unknown): number | null =>
  typeof value === 'number' && Number.isFinite(value) ? value : null

/** The trades, each with the tags of its first and its last order. */
function tradeRows(out: BacktestOutcome): TradeRow[] {
  const opened = new Map<number, string>()
  const closed = new Map<number, string>()
  for (const mark of out.markers ?? []) {
    const index = number(mark.tradeIndex)
    const tag = typeof mark.tag === 'string' ? mark.tag : ''
    if (mark.kind !== 'entry') closed.set(index, tag)
    else if (!opened.has(index)) opened.set(index, tag)
  }
  return (out.trades ?? []).map((trade): TradeRow => {
    const index = number(trade.index)
    const open = trade.isOpen === true
    return [
      number(trade.openedAt),
      open ? null : numberOrNull(trade.closedAt),
      String(trade.side ?? ''),
      number(trade.units),
      number(trade.entryPrice),
      open ? null : numberOrNull(trade.exitPrice),
      numberOrNull(trade.grossProfit),
      number(trade.charges),
      numberOrNull(trade.netProfit),
      opened.get(index) ?? '',
      open ? null : (closed.get(index) ?? ''),
    ]
  })
}

function equityRows(out: BacktestOutcome): EquityRow[] {
  return (out.equity ?? []).map((point) => [
    number(point.time),
    number(point.equity),
    number(point.exposure),
    number(point.drawdownPercent),
  ])
}

/** What the run was not, although it reached its last bar. */
function notAsAsked(job: BacktestJob, warm: boolean, out: BacktestOutcome): CodeProblem[] {
  const problems: CodeProblem[] = []
  const capital = number(out.summary?.capital)
  if (capital !== job.capital) {
    problems.push({
      message: `The "${CAPITAL_INPUT}" input is not the strategy's capital: it ran with ${capital}.`,
      fix: `Write capital = input(${job.capital}, "${CAPITAL_INPUT}") in strategy(...).`,
    })
  }
  const early = warm
    ? (out.trades ?? []).filter((one) => number(one.openedAt) < job.from).length
    : 0
  if (early > 0) {
    problems.push({
      message: `${early} of its trades opened before the start date, on the bars that only warm the indicators up.`,
      fix: `Keep ${TRADE_FROM_LINE} and add "and time >= tradeFrom" to every condition that opens a position.`,
    })
  }
  return problems
}

/** The job, run to what it comes to. */
export async function runJob(
  job: BacktestJob,
  channel: { bars: JobBars },
  fold: RunVia['fold']
): Promise<JobResult> {
  const compiled = await compileSource(FILE, job.script)
  if (compiled.problem) return { outcome: 'failed', message: compiled.problem }
  if (!compiled.ok || compiled.program === undefined) {
    return {
      outcome: 'code',
      problems: compiled.diagnostics
        .filter((one) => one.severity === 'error')
        .map((one) => ({
          message: one.message,
          line: one.line,
          column: one.column,
          code: one.code,
          fix: one.fix,
          source: one.sourceLine,
        })),
    }
  }
  if (compiled.kind !== 'strategy') {
    return {
      outcome: 'code',
      problems: [
        {
          message: 'This script is a study. Only a strategy places orders, so only one is tested.',
          fix: 'Declare it with strategy(...) in place of study(...).',
        },
      ],
    }
  }

  const program: unknown = JSON.parse(compiled.program)
  const declared = declaredOf(program)
  const declarations = inputsOf(program)
  const { inputs, warm, problems } = fill(job, declared, declarations)
  const facts = factsIn(job.facts)
  // The run itself refuses these as well; asked here, they come before the bars
  // and each with what to write instead.
  const wrong: CodeProblem[] = [
    ...allFaultsIn(program, inputs, runInstrumentFrom(job.interval, facts), facts?.lotSize ?? 1),
    ...problems,
  ]
  if (wrong.length > 0) return { outcome: 'code', problems: wrong }

  const ownCharges = declaredNumber(program, 'commission', inputs) !== 0
  const costs =
    job.charges === null || ownCharges
      ? undefined
      : scheduleFor(
          job.charges,
          declared?.product ?? '',
          declaredNumber(program, 'slippage', inputs)
        )

  const missing = new Set<string>()
  let noBars: string | null = null
  let asked = 0
  const out = await runProgram(
    compiled.program,
    {
      inputs,
      symbol: job.symbol,
      exchange: job.exchange,
      interval: job.interval,
      // The app knows the days: it was asked for them, and for the warm-up.
      startDate: '',
      endDate: '',
      ...(warm ? { range: { from: job.from, to: job.to } } : {}),
      ...(costs === undefined ? {} : { costs }),
      print: true,
    },
    {
      facts: async () => facts,
      contract: async () => contractFromFacts(job.symbol, job.exchange, { hasVolume: true }),
      stopped: () => false,
      fold,
      async history(query) {
        const own = asked === 0
        asked += 1
        const answer = await channel.bars(query, own, warm)
        const none = answer.status !== 'success' || (answer.data ?? []).length === 0
        if (none && own) noBars = answer.message || 'No bars came back for that range.'
        if (none && !own) missing.add(`${query.symbol} on ${query.exchange} (${query.interval})`)
        return answer
      },
    }
  )
  if (noBars !== null) return { outcome: 'no_data', message: noBars }
  // The engine would run on with that read empty, and nothing would say so.
  if (missing.size > 0) {
    const named = [...missing].join(', ')
    return { outcome: 'no_data', message: `No bars of ${named}, which the strategy reads.` }
  }
  // The engine refuses a run before its first bar for what the strategy
  // declares, so its words go back as something to put right.
  if (!out.ok) return { outcome: 'code', problems: [{ message: out.problem ?? '' }] }
  if (out.stopped) {
    return { outcome: 'stopped', stop: out.stopped, printed: [...(out.printed ?? [])] }
  }
  const unlike = notAsAsked(job, warm, out)
  if (unlike.length > 0) return { outcome: 'code', problems: unlike }
  if ((out.trades ?? []).length > MAX_TRADES) {
    return {
      outcome: 'code',
      problems: [
        {
          message: `It made more than ${MAX_TRADES} trades, which is more than a result can hold.`,
          fix: 'Trade less often, or test a shorter period.',
        },
      ],
    }
  }
  return {
    outcome: 'done',
    title: String((program as { meta?: { title?: unknown } }).meta?.title ?? ''),
    declared,
    inputs: declarations.map((one) => ({
      name: one.label,
      value: inputs[one.key] ?? defaultValueOf(one),
    })),
    charges: ownCharges ? 'declared' : costs === undefined ? 'none' : 'rate_card',
    warm,
    assumed: out.contract?.usedFallback === true,
    lot: out.contract?.lotSize ?? 1,
    summary: out.summary ?? {},
    trades: tradeRows(out),
    equity: equityRows(out),
    printed: [...(out.printed ?? [])],
  }
}
