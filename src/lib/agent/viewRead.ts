/**
 * One server read of a view or a card: `POST /agent/api/view-data`.
 *
 * Desktop: part of the web's `viewData.ts`, in a file of its own. The cards of
 * an answer read through it too, and need nothing else of what a view needs.
 */

import { isAxiosError } from 'axios'
import { webClient } from '@/api/client'
import { AGENT_API_BASE } from './stream'

/** Why a read did not answer, as the card says it. */
export type ViewReadState =
  | 'refused'
  | 'off'
  | 'failed'
  | 'no_data'
  | 'too_large'
  | 'rate_limited'
  | 'waiting'
  | 'unsaved'

/** A read that did not answer, in the trader's words. */
export class ViewReadError extends Error {
  readonly state: ViewReadState

  constructor(message: string, state: ViewReadState) {
    super(message)
    this.name = 'ViewReadError'
    this.state = state
  }
}

/** One answered read. */
export interface ViewAnswer {
  data: unknown
  /** The Sources line's words for it, e.g. `Quote INFY`. */
  source: string
  /** Seconds since the epoch, when the server read it. */
  asOf: number
  cached: boolean
}

const READ_STATES: ReadonlySet<string> = new Set([
  'refused',
  'off',
  'failed',
  'no_data',
  'too_large',
])

const RATE_LIMITED =
  'This view is reading faster than OpenAlgo allows. It reads again on its next refresh.'
const UNSAVED = 'This view reads once the chat is saved.'

function failure(error: unknown): ViewReadError {
  if (isAxiosError(error)) {
    if (error.response?.status === 429) return new ViewReadError(RATE_LIMITED, 'rate_limited')
    const body = error.response?.data as { message?: unknown; state?: unknown } | undefined
    const message =
      typeof body?.message === 'string' && body.message
        ? body.message
        : 'OpenAlgo could not be reached for this read.'
    const state =
      typeof body?.state === 'string' && READ_STATES.has(body.state) ? body.state : 'failed'
    return new ViewReadError(message, state as ViewReadState)
  }
  return new ViewReadError('OpenAlgo could not be reached for this read.', 'failed')
}

/**
 * Read one server view.
 *
 * @param conversationId - The chat the view is in; null before it is saved.
 * @param tool - A registry name.
 * @param args - The arguments the view wrote.
 * @throws ViewReadError when the read is refused or fails.
 */
export async function readView(
  conversationId: number | null,
  tool: string,
  args: Record<string, unknown>
): Promise<ViewAnswer> {
  if (conversationId === null) throw new ViewReadError(UNSAVED, 'unsaved')
  try {
    const response = await webClient.post(`${AGENT_API_BASE}/view-data`, {
      conversation_id: conversationId,
      tool,
      args,
    })
    const body = response.data as Record<string, unknown>
    return {
      data: inert(body.data),
      source: typeof body.source === 'string' ? body.source : '',
      asOf: typeof body.as_of === 'number' ? body.as_of : Date.now() / 1000,
      cached: body.cached === true,
    }
  } catch (error) {
    throw failure(error)
  }
}

/** Longest text an object shaped like a component is drawn as. */
const MAX_INERT_TEXT = 2_000
/** Deepest level of a read's answer a view sees; anything below is a placeholder. */
export const MAX_INERT_DEPTH = 32
const TOO_DEEP = '(nested too deep to show)'

/**
 * Data with every object shaped like an OpenUI element node turned into text.
 *
 * Security invariant: a read's answer comes from a broker or a connector, and
 * the Intelligent UI library draws any object with `type: "element"` as a
 * component wherever a cell or a text part may hold one (its `isElement` in
 * @openuidev/intelligent-ui-library 0.0.6 checks `type` alone). Such an
 * object is drawn as its JSON text instead.
 */
export function inert(value: unknown, depth = 0): unknown {
  if (value === null || typeof value !== 'object') return value
  if (depth > MAX_INERT_DEPTH) return TOO_DEEP
  if (Array.isArray(value)) return value.map((item) => inert(item, depth + 1))
  const record = value as Record<string, unknown>
  if (record.type === 'element') return JSON.stringify(record).slice(0, MAX_INERT_TEXT)
  const out: Record<string, unknown> = {}
  for (const [key, item] of Object.entries(record)) out[key] = inert(item, depth + 1)
  return out
}
