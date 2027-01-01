/**
 * Where a card's data comes from when it reads again in the browser:
 * `POST /agent/api/view-data` with the chat's id, a name of the server's
 * registry (`src-tauri/src/agent/views/registry.rs`) and the arguments. The
 * server decides what may be read; this only carries the call, with the
 * session and CSRF token of `webClient`.
 *
 * Desktop: the web's file also holds the live fields and the tool provider of
 * the interactive views, which the desktop does not draw yet.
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
      data: body.data,
      source: typeof body.source === 'string' ? body.source : '',
      asOf: typeof body.as_of === 'number' ? body.as_of : Date.now() / 1000,
      cached: body.cached === true,
    }
  } catch (error) {
    throw failure(error)
  }
}
