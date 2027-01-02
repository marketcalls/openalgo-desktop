/**
 * Desktop: the entry of the OpenScript runner the server build embeds
 * (docs/server-build.md, W4). The server runs each live run in QuickJS inside
 * its own process (`src-tauri/src/trading/runner/embedded/`), with no window
 * and no browser. This entry runs the same session, driver and transport as
 * the desktop's runner page (`main.ts`); only the way a request reaches the
 * app differs: the host answers it in process, so the run's token never
 * crosses a socket.
 *
 * Built into one classic script (`dist/runner-embedded.js`,
 * `vite.runner-embedded.config.ts`) that touches no DOM, no `location`, no
 * `URLSearchParams` and no `navigator`.
 */

import { loadText } from 'openalgo-script'
import { foldBacktest } from '@/lib/trading/backtestFold'
import { answerJob } from './job'
import { jobChannel } from './jobChannel'
import { runSession } from './session'
import { httpTransport } from './transport'

/** What one in-process request answers. */
export interface HostAnswer {
  status: number
  body: string
}

/** What the server's embedded host gives the run (the global `openalgoHost`). */
export interface EmbeddedHost {
  /** One request to this run's own routes, answered in process. */
  request(method: string, path: string, token: string, body: string | null): Promise<HostAnswer>
  /** The history replay is over: from here each bar, and each other call
   * into the run, has the per-bar time budget, not the replay's. */
  live(): void
  /** A bar is about to be executed: on a live run its time budget starts
   * now, so bars that arrived together are not timed as one. */
  bar(): void
}

/** The part of a `fetch` answer the transport reads. */
type Answer = Pick<Response, 'status' | 'ok' | 'json'>

/**
 * A `fetch` for {@link httpTransport} over the host's in-process request:
 * the method, the path, the run's token header and the body, nothing else.
 */
export function hostFetcher(host: EmbeddedHost): typeof fetch {
  const fetcher = async (input: RequestInfo | URL, init: RequestInit = {}): Promise<Answer> => {
    // A plain object, as `httpTransport` writes it: QuickJS has no `Headers`.
    const headers = (init.headers ?? {}) as Record<string, string>
    const token = headers['X-Runner-Token'] ?? ''
    const body = typeof init.body === 'string' ? init.body : null
    const answer = await host.request(init.method ?? 'GET', String(input), token, body)
    return {
      status: answer.status,
      ok: answer.status >= 200 && answer.status < 300,
      json: async () => JSON.parse(answer.body) as unknown,
    }
  }
  return fetcher as unknown as typeof fetch
}

/**
 * Run one short script job (`job.ts`). The engine runs on this thread, which is the
 * job's own.
 */
export function startJob(job: string, token: string, host: EmbeddedHost): Promise<void> {
  return answerJob(jobChannel(job, token, hostFetcher(host)), foldBacktest)
}

/** Run one live run to its end. */
export function startRun(run: string, token: string, host: EmbeddedHost): Promise<void> {
  return runSession(httpTransport(run, token, hostFetcher(host)), async () => loadText, {
    onLive: () => host.live(),
    beforeBar: () => host.bar(),
  })
}
