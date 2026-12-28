/**
 * Desktop: the running strategies that hold a position which is about to be closed.
 *
 * A close from the Positions page or a chart sends one order for the whole position. A strategy
 * that runs on the Strategies page and an OpenScript strategy that runs in Charts do not hear of
 * it: the next stop-loss, target or square-off can send the same quantity again, which opens a new
 * position the other way. So the question before the close names them, says that, and says where to
 * close the position instead. What could not be read is said too, never taken for "none".
 */

import { tradingApi } from '@/api/trading'
import { contractKey } from '@/lib/positionStrategies'
import type { BookMode, RunningHolding, RunningPositions, RunningStrategy } from '@/types/trading'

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

function holdersInWords(held: RunningHolding[], what: string): string {
  const isScript = held[0].kind === 'openscript'
  const names = listed(held.map(({ name }) => name))
  const one = new Set(held.map(({ name }) => name)).size === 1
  const kind = one ? 'The OpenScript strategy' : 'The OpenScript strategies'
  const who = isScript ? `${kind} ${names}` : names
  const mayHold = held.every(({ quantity }) => quantity === null)
  const holds = mayHold ? 'may hold' : one ? 'still holds' : 'still hold'
  const exits = isScript ? 'next exit' : 'stop-loss, target or square-off'
  const page = one ? `the page of ${names}` : 'the page of each strategy'
  const instead = isScript
    ? `press Stop for ${one ? 'it' : 'each of them'} in the Strategies panel in Charts instead.`
    : `use Close leg or Stop on ${page} instead.`
  return [
    `${who} ${one ? 'is' : 'are'} running and ${holds} ${what}.`,
    `${one ? 'It does' : 'They do'} not know of this close: ${one ? 'its' : 'their'} ${exits} can ${exitWord(held)} the same quantity again, ${AGAIN}`,
    `To avoid that, ${instead}`,
  ].join(' ')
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
  const key = closing && contractKey(closing, mode)
  const held = running.held.filter((each) => key === null || contractKey(each, mode) === key)
  const isKind = (kind: RunningStrategy['kind']) => held.filter((each) => each.kind === kind)
  const words = [isKind('strategy'), isKind('openscript')]
    .filter((group) => group.length > 0)
    .map((group) => holdersInWords(group, what))
  if (running.unread.length > 0) {
    const names = listed(running.unread.map(({ name }) => name))
    words.push(
      `OpenAlgo could not read what ${names} ${running.unread.length > 1 ? 'hold' : 'holds'}. An exit from there can send the same quantity again, ${AGAIN} Check your running strategies first.`
    )
  }
  return words
}
