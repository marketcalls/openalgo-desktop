import {
  agentQueryKeys,
  type BotRef,
  type CheckBack,
  type ReportChannel,
  type SendPlaces,
  type Watch,
} from './agent'
import { webClient } from './client'

const AGENT_API_BASE = '/agent/api'

const routines = () => [...agentQueryKeys.all, 'routines'] as const

/** The queries of the Automations page; whatever changes one reads all of them again. */
export const routineKeys = {
  all: routines,
  of: (scope: RoutineScope) => [...routines(), scope] as const,
  runs: (id: number) => [...routines(), 'runs', id] as const,
  calendar: (scope: RoutineScope, start: string, days: number) =>
    [...routines(), 'calendar', scope, start, days] as const,
  switches: (scope: RoutineScope) => [...routines(), 'switches', scope] as const,
  activeWatches: () => [...agentQueryKeys.all, 'active-watches'] as const,
  watchesOf: (scope: RoutineScope) => [...routineKeys.activeWatches(), scope] as const,
  activeCheckBacks: () => [...agentQueryKeys.all, 'active-check-backs'] as const,
  checkBacksOf: (scope: RoutineScope) => [...routineKeys.activeCheckBacks(), scope] as const,
  preview: (schedule: string) => [...agentQueryKeys.all, 'schedule-preview', schedule] as const,
  texts: (asked: RoutineTextsAsked) => [...agentQueryKeys.all, 'automation-texts', asked] as const,
}

/**
 * Whether automations run: Pause all, and each bot's "Automations on" by its
 * ref (`builtin` or the bot's id as text), for the bots of a scope.
 */
export interface AutomationSwitches {
  paused_all: boolean
  on: Record<string, boolean>
  /** The bots that hold something from an imported file: none of their automations trades on its own. */
  from_file: string[]
}

export async function getAutomationSwitches(scope: RoutineScope): Promise<AutomationSwitches> {
  const response = await webClient.get<{ data: AutomationSwitches }>(
    `${AGENT_API_BASE}/bots/${scope}/automations`
  )
  return response.data.data
}

/** Turn a bot's automations on or off; each routine keeps its own switch. */
export async function setBotAutomations(bot: RoutineBotRef, on: boolean): Promise<void> {
  await webClient.patch(`${AGENT_API_BASE}/bots/${bot}/automations`, { on })
}

/** Pause, or resume, every bot's automations; each bot and routine keeps its own switch. */
export async function setAutomationsPaused(paused: boolean): Promise<void> {
  await webClient.put(`${AGENT_API_BASE}/automations/pause`, { paused })
}

export type RoutineKind = 'once' | 'daily' | 'interval' | 'cron'

/** What starts a routine; set when it is made. */
export type RoutineTrigger = 'schedule' | 'webhook' | 'event'

/** The things in OpenAlgo an event routine can wait for. */
export type RoutineEventName =
  | 'order_placed'
  | 'order_filled'
  | 'order_rejected'
  | 'order_cancelled'
  | 'position_closed'

export interface RoutineEvent {
  on: RoutineEventName
  /** Only this symbol; empty for every symbol. */
  symbol: string
}

export interface RoutineSchedule {
  kind: RoutineKind
  /** IST: `YYYY-MM-DD HH:MM` for once, `HH:MM` otherwise. */
  at: string
  /** ISO weekday digits, `1` Monday to `7` Sunday. */
  days: string
  every_minutes: number | null
  until: string | null
  trading_days: boolean
  /** A cron line, `minute hour day month weekday`, read in IST; empty unless the kind is `cron`. */
  cron?: string
  /** How many runs a recurring schedule makes before it stops; 0 for no end. */
  repeat?: number
}

/**
 * A schedule as typed: a phrase such as `every minute from 9:15 to 15:30`,
 * `weekdays at 9:15`, `in 30m`, or a cron line such as `0 8 * * MON-FRI`, all in IST.
 */
export interface RoutineScheduleWords {
  text: string
  trading_days?: boolean
  repeat?: number
}

/** The texts of an automation on the page, with its id; null for a new one. */
export interface RoutineTextsAsked {
  id: number | null
  name: string
  task: string
}

/** Those texts as they would be stored, with each character nobody sees written out by the server. */
export interface RoutineTexts {
  name: string
  task: string
  /** Why the automation cannot trade on its own with them, as a save would say it. */
  refused: string | null
}

/** A schedule before it is saved: how it would be stored, in words, and when it would run. */
export interface SchedulePreview {
  schedule: RoutineSchedule
  described: string
  /** UTC ISO of the next three times. */
  next: string[]
  /** How many times it comes due on an IST day it runs. */
  runs_per_day: number
}

export interface RoutineOptions {
  web_search: boolean
  trading_enabled: boolean
  /** Its scheduled runs place orders with nobody asked; left out unless it is on. */
  may_trade?: boolean
  /**
   * The chat its results report into: the bot's `main` chat, its own `results`
   * chat, or a chat's id. A webhook or event routine, and one that runs more
   * often than every 15 minutes, always reports into its results chat.
   */
  report_to?: 'main' | 'results' | number
  /** The channels its results also go to ("Also send to"); empty for none. */
  send_to?: ReportChannel[]
  /** Set by the server when a channel is chosen. */
  send_places?: SendPlaces
}

/**
 * How a run reported: `quiet` (it found nothing new), `held` (waiting for its
 * chat to be free), `posted`, `asked` (posted with a question), or `none`.
 */
export type RoutineRunReport = 'quiet' | 'held' | 'posted' | 'asked' | 'none'

/**
 * `waiting`: a call's or an event's run the clock has yet to start. `ran`: a
 * check that finished without waking the bot.
 */
export type RoutineRunStatus =
  | 'waiting'
  | 'starting'
  | 'started'
  | 'ran'
  | 'failed'
  | 'missed'
  | 'skipped'

/** What an automation's run does: a turn of its bot, its own code, or a check that wakes the bot. */
export type RoutineRunKind = 'ai' | 'code' | 'check'

/** A check automation's check: a page whose words it watches, or its own code. */
export type RoutineCheck = { type: 'url'; url: string } | { type: 'code' }

/** The chart an automation's code runs on. */
export interface RoutineChart {
  symbol: string
  exchange: string
  interval: string
}

/** A script as the trader was shown it when they said yes to it. */
export interface ScriptShown extends RoutineChart {
  code: string
}

/** What brought a run: its schedule, Run now, a webhook call or an event. */
export type RoutineRunSource = 'schedule' | 'manual' | 'webhook' | 'event'

/** An order call a run made on its own, with nobody asked. */
export interface RoutineOrderCall {
  call: string
  action?: string
  quantity?: string
  symbol?: string
  exchange?: string
  /** `unknown`: no answer came, so it may be at the broker. */
  result: 'done' | 'queued for approval' | 'refused' | 'unknown'
  orderid?: string
  sandbox: boolean
  message?: string
  /** The call and what became of it, in words. */
  line: string
}

export interface RoutineRun {
  id: number
  routine_id: number
  /** UTC ISO: the scheduled time, or when the call or event came. */
  scheduled_for: string
  status: RoutineRunStatus
  manual: boolean
  source: RoutineRunSource
  /** The run's chat, once it started. */
  conversation_id: number | null
  /** Why a run failed, was missed or was skipped. */
  outcome: string | null
  /** How many scheduled times in a row a skipped run stands for. */
  times: number
  /** UTC ISO of the first of those times when there are several; `scheduled_for` is the newest. */
  first_for: string | null
  /** UTC ISO of when it started; the daily limit counts it on that IST day. */
  started_at: string | null
  /** Whether it is a turn of the bot, which the daily limit counts. */
  ai: boolean
  /** How it reported; null before its turn ended. */
  report: RoutineRunReport | null
  /** The chat it reported into. */
  report_to: number | null
  finished_at: string | null
  /** Each "Also send to" channel: `delivered`, or why it was not. */
  sent: Partial<Record<ReportChannel, string>>
  /** The order calls it made on its own, in order. */
  orders: RoutineOrderCall[]
  /** What its code found; null for a run without code, or one that found nothing new. */
  output: string | null
  /** How long its code took; null when none ran. */
  duration_ms: number | null
  created_at: string
}

/** What a routine's run waits for: a free background slot, or the trader's approval. */
export interface RoutineQueued {
  /** How many runs wait ahead of it for a slot; null while its running turn waits on the trader. */
  ahead: number | null
  /** "Waiting for a free slot (N ahead)", or "Waiting for your approval in the Inbox". */
  line: string
}

export interface Routine {
  id: number
  bot_id: number | null
  name: string
  task: string
  trigger: RoutineTrigger
  /** Null unless the trigger is `schedule`. */
  schedule: RoutineSchedule | null
  /** Null unless the trigger is `event`. */
  event: RoutineEvent | null
  /** Whether a webhook routine has an address; the address itself is never listed. */
  has_address: boolean
  /** A webhook routine's address, only in the answer that made or replaced it. */
  address?: string
  enabled: boolean
  options: RoutineOptions
  /** What a run does; set when it is made. */
  kind: RoutineRunKind
  /** Null unless the kind is `check`. */
  check: RoutineCheck | null
  /** Its code, in OpenScript, and the chart that runs on; null unless it has code. */
  code: string | null
  chart: RoutineChart | null
  /** Seconds a run of its code may take; null for the usual 60. */
  time_limit: number | null
  /** Whether the trader has read and approved its code as it is now: it runs only then. */
  code_approved: boolean
  /** UTC ISO of when a watched page was last kept; null before its first read. */
  check_read_at: string | null
  /** The most AI runs it starts in an IST day; Run now is not counted. */
  ai_runs_per_day: number
  /** AI runs it started today in IST; null when they could not be read. */
  ai_runs_today: number | null
  /** Runs left before a schedule with a repeat stops; null for no end. */
  runs_left: number | null
  /** Runs in a row that could not start. */
  failures: number
  /** Why the newest send to an "Also send to" channel failed; null once one goes through. */
  delivery_error: string | null
  /** The trigger in words. */
  described: string
  /** UTC ISO of the next run the clock will start; null when it is off or has none ahead. */
  next_at: string | null
  /**
   * UTC ISO of its next runs as the clock will start them, at most three: times past its daily
   * limit on AI runs and runs past what its repeat has left are left out. For a paused routine,
   * the runs it would start if turned on now, a repeat that made all its runs starting again.
   */
  next_runs: string[]
  /** A one-time routine that is off after its time: nothing is left to turn on. */
  done: boolean
  /**
   * A one-time routine still on after its time whose run has yet to start, as when every stream
   * was busy. The clock tries again until 12 hours after its time, then records it missed.
   */
  waiting: boolean
  /** How many times a scheduled routine comes due on an IST day it runs; null for the others. */
  runs_per_day: number | null
  /**
   * Whether its results go to its own results chat whatever it chose: a
   * webhook or event routine, or one that runs more often than every 15 minutes.
   */
  reports_apart: boolean
  /** What its run waits for, a free background slot or your approval; null when it waits for neither. */
  queued: RoutineQueued | null
  /** The fields the Automations page's last change replaced, which undo puts back; null for none. */
  undo: string[] | null
  last_run: RoutineRun | null
  created_at: string
  updated_at: string
}

/** One routine's times on one IST day, for the calendar. */
export interface RoutineCalendarDay {
  routine_id: number
  /** The IST day, `YYYY-MM-DD`. */
  date: string
  /** UTC ISO of the first of its runs that day after now, at most 24. */
  times: string[]
  /** How many runs it starts that day after now. */
  count: number
  /** UTC ISO of the last of those, or null when it starts none. */
  last: string | null
  /** How many of its times that day after now come past its daily limit on AI runs, so are skipped. */
  skipped: number
  /** UTC ISO of the first and last of those, or null when there are none. */
  skipped_from: string | null
  skipped_until: string | null
}

export interface RoutineValues {
  name?: string
  task?: string
  trigger?: RoutineTrigger
  schedule?: Partial<RoutineSchedule> | RoutineScheduleWords
  event?: RoutineEvent
  enabled?: boolean
  options?: RoutineOptions
  ai_runs_per_day?: number
  kind?: RoutineRunKind
  check?: RoutineCheck
  code?: string
  chart?: RoutineChart
  time_limit?: number | null
  /** The code and chart the trader read and said yes to: what is not this script does not run. */
  confirm_script?: ScriptShown
  /** The trader read what trading on its own does, and said yes: turning it on needs this. */
  confirms_trading_alone?: true
  /** The `updated_at` of the routine whose task they read then; a stored one needs it. */
  as_of?: string
}

/** A bot named in a routine route: its id, or `builtin`. */
export type RoutineBotRef = BotRef

/** Whose routines a listing reads: one bot's, or `all` for every bot's. */
export type RoutineScope = RoutineBotRef | 'all'

export async function listRoutines(scope: RoutineScope): Promise<Routine[]> {
  const response = await webClient.get<{ data: Routine[] }>(
    `${AGENT_API_BASE}/bots/${scope}/routines`
  )
  return response.data.data ?? []
}

export async function createRoutine(bot: RoutineBotRef, values: RoutineValues): Promise<Routine> {
  const response = await webClient.post<{ data: Routine }>(
    `${AGENT_API_BASE}/bots/${bot}/routines`,
    values
  )
  return response.data.data
}

export async function updateRoutine(id: number, values: RoutineValues): Promise<Routine> {
  const response = await webClient.patch<{ data: Routine }>(
    `${AGENT_API_BASE}/routines/${id}`,
    values
  )
  return response.data.data
}

export async function deleteRoutine(id: number): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/routines/${id}`)
}

/** Give a webhook routine a new address, shown this once; the old one stops at once. */
export async function replaceRoutineAddress(id: number): Promise<string> {
  const response = await webClient.post<{ data: { address: string } }>(
    `${AGENT_API_BASE}/routines/${id}/address`
  )
  return response.data.data.address
}

/** What the trader reads before an automation may trade on its own. */
export async function readRoutineTexts(asked: RoutineTextsAsked): Promise<RoutineTexts> {
  const response = await webClient.post<{ data: RoutineTexts }>(
    `${AGENT_API_BASE}/routines/texts`,
    asked
  )
  return response.data.data
}

/** A schedule's stored form, words and next times before it is saved; refused with what is accepted. */
export async function previewSchedule(
  schedule: Partial<RoutineSchedule> | RoutineScheduleWords
): Promise<SchedulePreview> {
  const response = await webClient.post<{ data: SchedulePreview }>(
    `${AGENT_API_BASE}/routines/preview`,
    { schedule }
  )
  return response.data.data
}

/** Put a routine back as it was before the Automations page's last change to it. */
export async function undoRoutineChange(id: number): Promise<Routine> {
  const response = await webClient.post<{ data: Routine }>(`${AGENT_API_BASE}/routines/${id}/undo`)
  return response.data.data
}

/** A routine's newest runs, newest first. */
export async function listRoutineRuns(id: number): Promise<RoutineRun[]> {
  const response = await webClient.get<{ data: RoutineRun[] }>(
    `${AGENT_API_BASE}/routines/${id}/runs`
  )
  return response.data.data ?? []
}

/** Where a bot's scheduled routines fall on `days` IST days from `start`, `YYYY-MM-DD`. */
export async function routineCalendar(
  scope: RoutineScope,
  start: string,
  days: number
): Promise<RoutineCalendarDay[]> {
  const response = await webClient.get<{ data: RoutineCalendarDay[] }>(
    `${AGENT_API_BASE}/bots/${scope}/routines/calendar`,
    { params: { start, days } }
  )
  return response.data.data ?? []
}

/** Start a run now, outside the schedule: the run, with its chat. */
export async function runRoutine(id: number): Promise<RoutineRun> {
  const response = await webClient.post<{ data: RoutineRun }>(
    `${AGENT_API_BASE}/routines/${id}/run`
  )
  return response.data.data
}

/** A bot's watches still on, watching or paused; every bot's for `all`. */
export async function listBotWatches(scope: RoutineScope): Promise<Watch[]> {
  const response = await webClient.get<{ data: Watch[] }>(`${AGENT_API_BASE}/bots/${scope}/watches`)
  return response.data.data ?? []
}

/** A bot's check-backs still to come, waiting or paused; every bot's for `all`. */
export async function listBotCheckBacks(scope: RoutineScope): Promise<CheckBack[]> {
  const response = await webClient.get<{ data: CheckBack[] }>(
    `${AGENT_API_BASE}/bots/${scope}/check-backs`
  )
  return response.data.data ?? []
}

/** Pause a watch, which is then not checked, or resume it. It still ends at its time. */
export async function setWatchPaused(id: number, paused: boolean): Promise<Watch> {
  const response = await webClient.patch<{ data: Watch }>(`${AGENT_API_BASE}/watches/${id}`, {
    paused,
  })
  return response.data.data
}

/** Pause a check-back, or resume it; one that came due while paused starts once resumed. */
export async function setCheckBackPaused(id: number, paused: boolean): Promise<CheckBack> {
  const response = await webClient.patch<{ data: CheckBack }>(
    `${AGENT_API_BASE}/check-backs/${id}`,
    { paused }
  )
  return response.data.data
}
