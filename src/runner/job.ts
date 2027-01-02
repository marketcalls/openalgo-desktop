/**
 * Desktop: one short script job, from what the app asks to what it is answered.
 *
 * The app knows a job by its kind (`trading/script_jobs/kind.rs`, `Places::name`)
 * and hands the rest over as it is; here the kind decides what is done with it.
 * It runs in a hidden window of its own on the desktop (`jobMain.ts`) and in
 * QuickJS inside the server build (`embedded.ts`).
 */

import type { RunVia } from '@/lib/trading/backtestRun'
import { type BacktestJob, runJob } from './backtest'
import type { JobChannel } from './jobChannel'

/** What a kind does with its job: it reads bars, runs its script with `fold` and
 * answers something JSON can carry. */
type Kind = (
  job: unknown,
  channel: Pick<JobChannel, 'bars'>,
  fold: RunVia['fold']
) => Promise<unknown>

const KINDS: Readonly<Record<string, Kind>> = {
  backtest: (job, channel, fold) => runJob(job as BacktestJob, channel, fold),
}

/** Ask for the job, run it and answer, whatever happened. */
export async function answerJob(channel: JobChannel, fold: RunVia['fold']): Promise<void> {
  let answer: unknown
  try {
    const { kind, job } = await channel.job()
    if (!Object.hasOwn(KINDS, kind)) throw new Error(`there is no job called ${kind}`)
    answer = await KINDS[kind](job, channel, fold)
  } catch (failed) {
    // For the log alone.
    console.error('The script job could not be run.', failed)
    await channel.failed()
    return
  }
  await channel.answer(answer)
}
