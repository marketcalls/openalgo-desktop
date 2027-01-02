/**
 * Desktop: a short script job's way to the app, over the job's own four routes
 * (`server/routes/openscript_runner/jobs.rs`).
 *
 * **A script reaches nothing from here.** A program is data the engine walks: the
 * language has no way to call JavaScript, to fetch or to open a file. What the page
 * can ask is this one job's script, its bars, to be believed alive and to answer,
 * under a secret that is worth nothing once the job is over. Nothing takes an order.
 */

import type { HistoryAnswer, HistoryQuery } from '@/lib/trading/backtestRun'

/** What the app asks of the page: a kind, and the job as that kind reads it. */
export interface GivenJob {
  kind: string
  job: unknown
}

export interface JobChannel {
  job(): Promise<GivenJob>
  /** The bars of the job's own series, or of another one its script reads;
   * `warm` asks for the bars before its first day as well. */
  bars(query: HistoryQuery, own: boolean, warm: boolean): Promise<HistoryAnswer>
  /** The page is still there. */
  here(): Promise<void>
  answer(answer: unknown): Promise<void>
  /** There is no answer: the app tells the trader in its own words. */
  failed(): Promise<void>
}

/** The channel over the app's routes. `fetcher` is the browser's, or the server
 * build's in-process one (`embedded.ts`). */
export function jobChannel(job: string, token: string, fetcher: typeof fetch): JobChannel {
  const base = `/openscript/job/host/${encodeURIComponent(job)}`
  const call = async (path: string, body?: unknown): Promise<Record<string, unknown>> => {
    const response = await fetcher(`${base}${path}`, {
      method: body === undefined ? 'GET' : 'POST',
      headers: {
        Accept: 'application/json',
        'X-Runner-Token': token,
        ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      credentials: 'omit',
      cache: 'no-store',
    })
    return (await response.json()) as Record<string, unknown>
  }
  return {
    async job() {
      const answer = await call('/spec')
      if (answer.status !== 'success') throw new Error(String(answer.message ?? ''))
      return { kind: String(answer.kind ?? ''), job: answer.job }
    },
    async bars(query, own, warm) {
      const asked = own
        ? [`warm=${warm ? 1 : 0}`]
        : [
            `warm=${warm ? 1 : 0}`,
            `symbol=${encodeURIComponent(query.symbol)}`,
            `exchange=${encodeURIComponent(query.exchange)}`,
            `interval=${encodeURIComponent(query.interval)}`,
          ]
      return (await call(`/bars?${asked.join('&')}`)) as unknown as HistoryAnswer
    },
    async here() {
      await call('/here', {})
    },
    async answer(answer) {
      await call('/result', { answer })
    },
    async failed() {
      await call('/result', { stopped: 'failed' })
    },
  }
}
