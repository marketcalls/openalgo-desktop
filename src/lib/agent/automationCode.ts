// Desktop: an automation's own code. The web runs Python here; the desktop runs
// OpenScript, which reads the bars of one chart and nothing else
// (src-tauri/src/agent/routines/script).

import type { Routine, RoutineChart, ScriptShown } from '@/api/agentRoutines'
import { languageInterval } from '@/lib/trading/openscriptIntervals'

/** The longest script the server stores, in characters. */
export const CODE_CHARS = 20_000
/** Seconds a run of it may take when none is set, and what the server allows. */
export const TIME_LIMIT = 60
export const MIN_TIME_LIMIT = 5
export const MAX_TIME_LIMIT = 300

const CODES = '1m 2m 3m 5m 10m 15m 20m 30m 1h 2h 3h 4h D W M'.split(' ')
/** The bars a script can run on: OpenAlgo's intervals the language has a word for. */
export const SCRIPT_INTERVALS: readonly string[] = CODES.filter(
  (code) => languageInterval(code) !== null
)

export const PLACES_NO_ORDERS =
  'Its code reads price bars and nothing else, and it places no orders. To trade with a script, deploy it from Charts.'

/** Why an automation made of code does not run, where the trader has not approved it. */
export const CODE_UNREAD = 'You have not approved its code as it is now, so it does not run.'

/** `NIFTY on NSE_INDEX, 5m bars`. */
export function chartWords({ symbol, exchange, interval }: RoutineChart): string {
  return `${symbol} on ${exchange}, ${interval} bars`
}

/** The script as the trader reads it before they say yes; the server compares it letter for letter. */
export function scriptShown(code: string, chart: RoutineChart): ScriptShown {
  return {
    code,
    symbol: chart.symbol.trim().toUpperCase(),
    exchange: chart.exchange,
    interval: chart.interval,
  }
}

/** Whether an automation has code the trader has yet to read and approve. */
export function codeIsUnread(routine: Pick<Routine, 'code' | 'code_approved'>): boolean {
  return routine.code !== null && !routine.code_approved
}

/** One line of a script, with its number. */
export interface CodeLine {
  number: number
  text: string
}

/** A script's lines, numbered as the compiler numbers them. */
export function codeLines(code: string): CodeLine[] {
  const lines = code.replace(/\n$/, '').split('\n')
  return lines.map((text, at) => ({ number: at + 1, text }))
}

/** A line wider than this is said to go on over several rows. */
const LONG_LINE = 120
/** How many characters wide a tab is drawn. */
const TAB = ' '.repeat(8)
/** As many empty lines in a row may put what follows them out of sight. */
const WIDE_GAP = 8

/** What of a script could be overlooked while it is read: very long lines, and wide gaps. */
export function easyToMiss(lines: readonly CodeLine[]): string[] {
  const long = lines.filter(({ text }) => text.replaceAll('\t', TAB).length > LONG_LINE)
  const said = long.map(
    ({ number }) => `Line ${number} is long and goes on over several rows. Read it to its end.`
  )
  let empty = 0
  for (const { number, text } of lines) {
    if (text.trim() === '') {
      empty += 1
      continue
    }
    if (empty >= WIDE_GAP) {
      said.push(`Lines ${number - empty} to ${number - 1} are empty: the code goes on after them.`)
    }
    empty = 0
  }
  return said
}

/** How long a run's code took: `0.4 s`, `12 s`. */
export function durationLabel(ms: number): string {
  return ms < 10_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms / 1000)} s`
}

/** What the compiler says of a script, before the trader lets it run. */
export interface ScriptReading {
  /** Why it cannot run, one line each; empty for one that can. */
  faults: string[]
  /** Whether it can raise an alert. */
  alerts: boolean
}

const NO_ALERT =
  'It has no alert(), so it can never wake the bot. Add one where the bot is to look.'

/** Compiles a script as the run does, and says what keeps it from running. */
export async function readScript(code: string, wakes: boolean): Promise<ScriptReading> {
  const { compileSource } = await import('@/lib/trading/openscriptFiles')
  const compiled = await compileSource('automation.oscript', code)
  if (!compiled.ok || compiled.program === undefined) {
    const errors = compiled.diagnostics.filter((one) => one.severity === 'error')
    const faults = errors.map(({ line, message, fix }) => `Line ${line}: ${message} ${fix ?? ''}`)
    return {
      faults: faults.length > 0 ? faults : [compiled.problem ?? 'It does not compile.'],
      alerts: false,
    }
  }
  const program: { outputs?: { alerts?: unknown[] } } = JSON.parse(compiled.program)
  const alerts = (program.outputs?.alerts ?? []).length > 0
  return { faults: wakes && !alerts ? [NO_ALERT] : [], alerts }
}
