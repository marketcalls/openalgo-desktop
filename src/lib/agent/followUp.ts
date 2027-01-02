/**
 * What a message sent while the bot works does: `steer` takes it into the
 * running turn, `queue` keeps it for a turn of its own once this one ends,
 * `restart` stops the turn and the work it started and sends it then.
 *
 * Enter does the trader's default (Agent settings), Ctrl or Cmd with Enter
 * does the other one, and the menu beside Send offers all three. The server
 * makes the final call from what the running turn can take, so this only
 * decides what the trader asked for.
 */

export type FollowUp = 'steer' | 'queue' | 'restart'
export type FollowUpDefault = Exclude<FollowUp, 'restart'>

export const DEFAULT_FOLLOW_UP: FollowUpDefault = 'steer'

export function parseFollowUpDefault(raw: unknown): FollowUpDefault {
  return raw === 'queue' ? 'queue' : DEFAULT_FOLLOW_UP
}

/**
 * What sending does now: null while nothing runs (an ordinary send), queue
 * when the turn cannot take a message, else the default or, with the
 * alternate key, the other one.
 */
export function resolveFollowUp({
  running,
  alternate,
  preferred,
  canSteer,
}: {
  running: boolean
  alternate: boolean
  preferred: FollowUpDefault
  canSteer: boolean
}): FollowUp | null {
  if (!running) return null
  if (!canSteer) return 'queue'
  if (!alternate) return preferred
  return preferred === 'steer' ? 'queue' : 'steer'
}

/** The send menu: what Enter does first, the other one where the turn can be steered, then restart. */
export function followUpChoices(preferred: FollowUpDefault, canSteer: boolean): FollowUp[] {
  const first: FollowUp = canSteer ? preferred : 'queue'
  const other: FollowUp | null = canSteer ? (preferred === 'steer' ? 'queue' : 'steer') : null
  return other ? [first, other, 'restart'] : [first, 'restart']
}

export function isMacPlatform(): boolean {
  return typeof navigator !== 'undefined' && /mac|iphone|ipad/i.test(navigator.userAgent)
}

/** Ctrl with Enter, or Cmd with Enter on a Mac, sends the other way. */
export function isAlternateSend(event: { ctrlKey: boolean; metaKey: boolean }): boolean {
  return event.ctrlKey || event.metaKey
}

export function alternateSendLabel(mac: boolean = isMacPlatform()): string {
  return mac ? 'Cmd+Enter' : 'Ctrl+Enter'
}

export const FOLLOW_UP_LABELS: Record<FollowUp, string> = {
  steer: 'Steer now',
  queue: 'Queue',
  restart: 'Stop and send',
}

/** What each choice does, under its name in the send menu. */
export function followUpHint(choice: FollowUp): string {
  if (choice === 'steer') return 'Steer it into the running turn'
  if (choice === 'queue') return 'Run after the current turn'
  return 'Start the turn over with this message. Also stops the work it started'
}

/** What the empty box says while the bot works. */
export function followUpPlaceholder(name: string, followUp: FollowUp): string {
  const who = name || 'Your bot'
  if (followUp === 'steer') return `${who} is working. Enter sends this into the running turn`
  if (followUp === 'restart') return `${who} is working. Enter stops it and sends this`
  return `${who} is working. Sends when this turn finishes`
}

/** The Send button's name while the bot works: what pressing it does now. */
export function followUpSendLabel(followUp: FollowUp, name: string): string {
  const who = name || 'your bot'
  if (followUp === 'steer') return `Add this to what ${who} is doing`
  if (followUp === 'restart') return `Stop ${who} and send this`
  return `Send when ${who} is done`
}

/**
 * The newest turn of a thread. A summary is no word in it, so what stands
 * before one is still the newest; a fresh start leaves it behind.
 */
export function newestTurn<T extends { compaction: { by: string } | null }>(
  messages: readonly T[]
): T | null {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const { compaction } = messages[index]
    if (!compaction || compaction.by === 'fresh') return messages[index]
  }
  return null
}

interface AskedTurn {
  role: string
  origin: unknown
  sentMidTurn: boolean
}

/**
 * The chat's newest turn was started by OpenAlgo, a check-back or a watch: its
 * question is a message the trader did not type. Such a turn takes no message
 * in, so one sent while it runs waits for a turn of its own.
 */
export function serverStartedTurn(messages: readonly AskedTurn[]): boolean {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index]
    if (message.role === 'user' && !message.sentMidTurn) return message.origin != null
  }
  return false
}

interface RepliedTurn extends AskedTurn {
  id: string
  compaction: { by: string } | null
  report: unknown
}

/**
 * The bot's direct reply to the question the trader typed last: the only
 * answer a retry may replace. A retry deletes everything after that question,
 * so none is offered under an automation's report, which is never removed, nor
 * under an answer OpenAlgo started, whose question nobody typed.
 */
export function retryableReply(messages: readonly RepliedTurn[]): string | null {
  const reply = newestTurn(messages)
  if (reply?.role !== 'assistant' || reply.report) return null
  return serverStartedTurn(messages) ? null : reply.id
}

interface WaitingTurn {
  role: string
  compaction: { by: string } | null
  pending: unknown
  questions: readonly unknown[]
}

/**
 * The chat waits on the trader: its newest answer holds an approval or a
 * question card. A message sent then waits too, and the server sends it only
 * after the trader has answered, so it never answers the card for them.
 */
export function waitsOnTrader(messages: readonly WaitingTurn[]): boolean {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const turn = messages[index]
    if (turn.role !== 'assistant') continue
    // Whatever the trader said after a question answered it.
    return turn.pending != null || (turn.questions.length > 0 && turn === newestTurn(messages))
  }
  return false
}
