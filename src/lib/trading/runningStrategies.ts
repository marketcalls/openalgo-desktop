/**
 * Desktop: the running strategies that hold a position which is about to be closed.
 *
 * A close from the Positions page or a chart sends one order for the whole position. A strategy
 * that runs on the Strategies page and an OpenScript strategy that runs in Charts do not hear of
 * it: the next stop-loss, target or square-off can send the same quantity again, which opens a new
 * position the other way. So the question before the close names them, says that, and says where to
 * close the position instead. While an order of theirs is not settled, it says what is true then: the
 * strategy may send nothing, and its own controls may close nothing. What could not be read is said
 * too, never taken for "none".
 */

import { tradingApi } from '@/api/trading'
import { contractKey } from '@/lib/positionStrategies'
import type {
  BookMode,
  RunningHolding,
  RunningPositions,
  RunningStage,
  RunningStrategy,
} from '@/types/trading'

/** The contract a close acts on, or null for every open position. */
export type Closing = Pick<RunningHolding, 'symbol' | 'exchange' | 'product'> | null

/** What the running strategies hold in `mode`, or null when it could not be read. */
export async function readRunning(mode: BookMode): Promise<RunningPositions | null> {
  try {
    const answer = await tradingApi.getRunningPositions(mode)
    const readable =
      answer.status === 'success' &&
      answer.mode === mode &&
      Array.isArray(answer.held) &&
      Array.isArray(answer.unread)
    return readable ? answer : null
  } catch {
    // Said in the question, which is asked because of it.
    return null
  }
}

const AGAIN = 'which would open a new position the other way.'

const AND = new Intl.ListFormat('en', { type: 'conjunction' })
const listed = (names: string[]) => AND.format([...new Set(names)])

/** What their exits do to `held`: sell a long position, buy back a short one. */
function exitWord(held: RunningHolding[]): string {
  if (held.every(({ quantity }) => quantity !== null && quantity > 0)) return 'sell'
  if (held.every(({ quantity }) => quantity !== null && quantity < 0)) return 'buy'
  return 'send'
}

/** What can still be sent for the position, and who sends it. */
const AUTOMATIC = 'stop-loss, target or square-off'

/** Those that hold it and can close it themselves. */
function holdersInWords(held: RunningHolding[], what: string): string {
  const isScript = held[0].kind === 'openscript'
  const names = listed(held.map(({ name }) => name))
  const one = new Set(held.map(({ name }) => name)).size === 1
  const kind = one ? 'The OpenScript strategy' : 'The OpenScript strategies'
  const who = isScript ? `${kind} ${names}` : names
  const exits = isScript ? 'next exit' : AUTOMATIC
  const page = one ? `the page of ${names}` : 'the page of each strategy'
  const instead = isScript
    ? `press Stop for ${one ? 'it' : 'each of them'} in the Strategies panel in Charts instead.`
    : `use Close leg or Stop on ${page} instead.`
  return [
    `${who} ${one ? 'is' : 'are'} running and still ${one ? 'holds' : 'hold'} ${what}.`,
    `${one ? 'It does' : 'They do'} not know of this close: ${one ? 'its' : 'their'} ${exits} can ${exitWord(held)} the same quantity again, ${AGAIN}`,
    `To avoid that, ${instead}`,
  ].join(' ')
}

type Unsettled = Exclude<RunningStage, 'holds' | 'waiting'>

/** One strategy on the Strategies page whose position cannot simply be closed there. */
function strategyInWords(name: string, stage: Unsettled, what: string): string {
  switch (stage) {
    case 'entering':
      return `${name} is running and may hold ${what}: its entry has not filled completely yet, as far as OpenAlgo knows. It does not know of this close: its ${AUTOMATIC} can send the same quantity again, ${AGAIN} To avoid that, press Stop on the page of ${name} instead: it cancels the rest of the entry and closes what has filled. Close leg works only once the entry has filled.`
    case 'leaving':
      return `${name} has already sent an exit for ${what}, which has not filled completely yet, as far as OpenAlgo knows. If you close here too, both orders can fill, ${AGAIN} Check that exit in the Order Book first. If it is cancelled or refused, ${name} still counts the position as its own and can send another exit.`
    case 'unanswered':
      return `${name} is running and may hold ${what}: an entry it sent has had no answer yet. Until that is settled, no ${AUTOMATIC} is sent for it, and Close leg and Stop cannot close it. If the order is found after you close here, ${name} counts the position as its own and can send the same quantity again, ${AGAIN} Check Unconfirmed Orders on the Health page first.`
    case 'unwatched':
      return `${name} may hold ${what}, but OpenAlgo does not watch it: its run could not be read back from its orders. No ${AUTOMATIC} is sent for it, and Close leg and Stop cannot close it. Closing here does not end the run. OpenAlgo tries to read it back at its next start. If it can, ${name} counts the position as its own again and can send the same quantity again, ${AGAIN.slice(0, -1)}, so look at the page of ${name} then.`
  }
}

/** The same for an OpenScript strategy. Its Stop cancels what is open, so an exit on its way is no case of its own. */
function scriptInWords({ name, quantity, stage }: RunningHolding, what: string): string {
  const who = `The OpenScript strategy ${name} is running and`
  const holds = quantity === null ? `may hold ${what}:` : `still holds ${what}, but`
  if (stage === 'unanswered') {
    return `${who} ${holds} an order it sent has had no answer yet. Until that is settled, it sends no other order, and Stop cannot close its position. Once it is settled, its next exit can send the same quantity again, ${AGAIN} Check Unconfirmed Orders on the Health page first.`
  }
  if (stage === 'waiting') {
    return `${who} ${holds} an order of it waits for your approval in the Action Center. It does not know of this close: an exit that you approve there later, or its next exit, can send the same quantity again, ${AGAIN} Stop cannot close its position while an order waits. To avoid that, approve or reject what waits, then press Stop for it in the Strategies panel in Charts instead.`
  }
  return `${who} may hold ${what}: an order of it has not filled completely yet, as far as OpenAlgo knows. It does not know of this close: its next exit can send the same quantity again, ${AGAIN} To avoid that, press Stop for it in the Strategies panel in Charts instead: it cancels what is still open and closes what has filled.`
}

function unsettledInWords(held: RunningHolding, what: string): string {
  if (held.kind === 'openscript') return scriptInWords(held, what)
  return strategyInWords(held.name, held.stage as Unsettled, what)
}

/** What is closed, by the product it is held under: NRML where the broker has no MIS. */
function asHeld(closing: NonNullable<Closing>, { nrml_only = [] }: RunningPositions) {
  const isCarried = closing.product === 'MIS' && nrml_only.includes(closing.exchange)
  return isCarried ? { ...closing, product: 'NRML' } : closing
}

/**
 * What the question before a close says of the running strategies, a paragraph each. Empty when
 * none of them holds what is closed, and only then.
 */
export function runningInWords(
  running: RunningPositions | null,
  mode: BookMode,
  closing: Closing
): string[] {
  const what = closing ? 'this position' : 'a position'
  if (!running) {
    return [
      `OpenAlgo could not read whether a running strategy holds ${what}. If one does, its stop-loss, target or square-off can send the same quantity again, ${AGAIN} Check the Strategies page and the Strategies panel in Charts first.`,
    ]
  }
  const key = closing && contractKey(asHeld(closing, running), mode)
  const held = running.held.filter((each) => key === null || contractKey(each, mode) === key)
  const holders = held.filter(({ stage }) => stage === 'holds')
  const isKind = (kind: RunningStrategy['kind']) => holders.filter((each) => each.kind === kind)
  const unsettled = held.filter(({ stage }) => stage !== 'holds')
  const words = [isKind('strategy'), isKind('openscript')]
    .filter((group) => group.length > 0)
    .map((group) => holdersInWords(group, what))
    .concat([...new Set(unsettled.map((each) => unsettledInWords(each, what)))])
  if (running.unread.length > 0) {
    const names = listed(running.unread.map(({ name }) => name))
    words.push(
      `OpenAlgo could not read what ${names} ${running.unread.length > 1 ? 'hold' : 'holds'}. An exit from there can send the same quantity again, ${AGAIN} Check your running strategies first.`
    )
  }
  return words
}
