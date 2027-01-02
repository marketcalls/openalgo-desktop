// Desktop: a bot's change to an automation, as its approval card shows it. The
// server draws the card from the change itself (the automation as it is stored
// once the trader approves), never from the model's words for it.

import { chartWords, PLACES_NO_ORDERS } from './automationCode'
import { KIND_WORD } from './automations'
import { ORDER_CALLS } from './tradesAlone'

/** One line of the card; `was` where the change gives it another value. */
export interface AutomationLine {
  label: string
  value: string
  was: string | null
}

export interface AutomationRequest {
  headline: string
  lines: AutomationLine[]
  task: string
  /** The task it has now, where the change gives it another. */
  taskWas: string | null
  /** What the change does beyond what the lines say. */
  effect: string | null
  /** The whole script a call saves, and the one it has now; null for a call that saves none. */
  code: { whole: string; was: string | null } | null
}

type Args = Record<string, unknown>

/** The Agent's tools that change automations. */
const AUTOMATION_TOOLS: ReadonlySet<string> = new Set([
  'routine_manage',
  'routine_code',
  'routine_resume',
  'routine_delete',
])

export function isAutomationTool(tool: string): boolean {
  return AUTOMATION_TOOLS.has(tool)
}

function text(value: unknown): string | null {
  return typeof value === 'string' && value !== '' ? value : null
}

const VERBS: Readonly<Record<string, string>> = {
  create: 'Make',
  change: 'Change',
  pause: 'Pause',
  resume: 'Resume',
  delete: 'Delete',
  code: 'Replace the code of',
}

const EFFECTS: Readonly<Record<string, string>> = {
  pause: 'It stops running until it is resumed.',
  resume: 'It runs by itself again.',
  delete: 'It stops running, and its run history goes with it. This cannot be undone.',
}

interface Stored {
  name: string
  when: string
  task: string
  aiRuns: number
  /** The chat its reports go to. */
  reportsInto: string
}

/** What the server leaves out of a card: it is where reports go unless the trader chose otherwise. */
const BOTS_CHAT = "The bot's chat"

function stored(value: unknown): Stored | null {
  const args = (value ?? {}) as Args
  const [name, when] = [text(args.name), text(args.when)]
  // What an automation made of code does stands in its code.
  const task = text(args.task) ?? (args.kind === 'code' ? '' : null)
  const aiRuns = args.ai_runs_per_day
  if (name === null || when === null || task === null || typeof aiRuns !== 'number') return null
  return { name, when, task, aiRuns, reportsInto: text(args.reports_into) ?? BOTS_CHAT }
}

function line(label: string, value: string, before: string | undefined): AutomationLine {
  return { label, value, was: before === undefined || before === value ? null : before }
}

/** What it may do with orders once the card is approved. */
function ordersLine(args: Args): string {
  if (args.trades_alone === true) {
    return `It trades on its own: its scheduled runs place up to ${ORDER_CALLS} orders each without asking you.`
  }
  return args.offers_orders
    ? 'It may offer you orders. Each one waits for you to approve it.'
    : 'It offers no orders.'
}

const limit = (automation: Stored) => `At most ${automation.aiRuns} a day`

/** Where the answers to its task go, as far as that is not the bot's own chat. */
function reportLines(
  after: Stored,
  before: Stored | null,
  channels: string | null
): AutomationLine[] {
  const apart = [after, before].some((one) => one !== null && one.reportsInto !== BOTS_CHAT)
  return [
    ...(apart ? [line('Reports go to', after.reportsInto, before?.reportsInto)] : []),
    ...(channels === null ? [] : [line('Reports also go to', channels, undefined)]),
  ]
}

interface Saved {
  code: string
  chart: string
  seconds: number
}

/** A script on a card; null when any part of it is not there. */
function saved(value: unknown): Saved | null {
  const args = (value ?? {}) as Args
  const chart = (args.chart ?? {}) as Args
  const [code, symbol, exchange, interval] = [
    text(args.code),
    text(chart.symbol),
    text(chart.exchange),
    text(chart.interval),
  ]
  const seconds = args.time_limit
  if (code === null || typeof seconds !== 'number') return null
  if (symbol === null || exchange === null || interval === null) return null
  return { code, chart: chartWords({ symbol, exchange, interval }), seconds }
}

const WAKES: Readonly<Record<string, string>> = {
  code: 'No AI runs. What its code finds on a new bar is reported to you.',
  check: 'Its code runs first. An alert of it on a new bar wakes the bot with the task below.',
}

/** A script a bot wrote, to be saved and run; null unless all of what would run is on the card. */
function codeRequest(args: Args): AutomationRequest | null {
  const [after, script] = [stored(args), saved(args)]
  const kind = args.kind === 'code' || args.kind === 'check' ? args.kind : null
  const replaces = typeof args.routine === 'number' && args.routine > 0
  const was = replaces ? saved(args.before) : null
  if (after === null || script === null || kind === null || (replaces && was === null)) return null
  if (typeof args.paused !== 'boolean' || typeof args.offers_orders !== 'boolean') return null
  const bot = text(args.bot)
  const seconds = (of: Saved) => `${of.seconds} seconds a run`
  const wakes = kind === 'check'
  return {
    headline: replaces
      ? `${VERBS.code} the automation ${after.name} (#${args.routine})`
      : `Make the automation ${after.name}, which runs code`,
    lines: [
      ...(bot === null ? [] : [line('Bot', bot, undefined)]),
      line('What runs', `${KIND_WORD[kind]}. ${WAKES[kind]}`, undefined),
      line('Chart', script.chart, was?.chart),
      line('Runs', after.when, undefined),
      line('Time limit', seconds(script), was ? seconds(was) : undefined),
      line(
        'State',
        args.paused
          ? 'Paused. It runs once you turn it on.'
          : 'On. It runs by itself once you approve this.',
        undefined
      ),
      ...(wakes ? [line('AI runs', limit(after), undefined)] : []),
      ...reportLines(after, null, text(args.also_sends_to)),
      line('Orders', PLACES_NO_ORDERS, undefined),
      ...(wakes
        ? [
            line('When the bot is woken', ordersLine(args), undefined),
            line('Web search', args.web_search === true ? 'On' : 'Off', undefined),
          ]
        : []),
    ],
    task: after.task,
    taskWas: null,
    effect: null,
    code: { whole: script.code, was: was?.code ?? null },
  }
}

/** The change on a card; null when the card does not say what it is. */
export function automationRequest(args: Args): AutomationRequest | null {
  return args.action === 'code' ? codeRequest(args) : plainRequest(args)
}

function plainRequest(args: Args): AutomationRequest | null {
  const action = text(args.action) ?? ''
  const verb = Object.hasOwn(VERBS, action) ? VERBS[action] : null
  const after = stored(args)
  const before = args.before === undefined ? null : stored(args.before)
  const unread = (action === 'change') !== (before !== null)
  if (verb === null || after === null || unread || typeof args.offers_orders !== 'boolean') {
    return null
  }
  const called = before?.name ?? after.name
  const bot = text(args.bot)
  const page = text(args.watches)
  return {
    headline:
      action === 'create'
        ? `Make the automation ${called}`
        : `${verb} the automation ${called} (#${args.routine})`,
    lines: [
      ...(before && before.name !== after.name ? [line('Name', after.name, before.name)] : []),
      ...(bot === null ? [] : [line('Bot', bot, undefined)]),
      line('Runs', after.when, before?.when),
      ...(page === null
        ? []
        : [line('Reads first', `${page}. The bot is asked only when it changed.`, undefined)]),
      line('AI runs', limit(after), before ? limit(before) : undefined),
      ...reportLines(after, before, text(args.also_sends_to)),
      line('Orders', ordersLine(args), undefined),
      line('Web search', args.web_search === true ? 'On' : 'Off', undefined),
    ],
    task: after.task,
    taskWas: before && before.task !== after.task ? before.task : null,
    effect: Object.hasOwn(EFFECTS, action) ? EFFECTS[action] : null,
    code: null,
  }
}

/** Why a card without its automation cannot be approved. */
export function automationUnread(args: Args, missing: readonly string[]): string {
  return missing.includes('routine')
    ? `Automation #${args.routine} is not there, or this chat may not change it, so this cannot be approved. Reject it and ask again.`
    : 'What would change did not arrive, so it cannot be approved. Reject it and ask again.'
}
