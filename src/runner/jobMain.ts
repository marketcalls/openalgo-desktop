/**
 * Desktop: the entry of a short script job's page (`openscript-job.html`), which
 * the app opens in a hidden window for one job and closes after it.
 *
 * The engine runs on a worker, so this page can keep saying that it is there: the
 * app ends a job whose page has gone quiet, which is how it learns that the
 * window's process failed.
 */

import { runOnWorker } from '@/lib/trading/backtestWorker'
import { answerJob } from './job'
import { jobChannel } from './jobChannel'
import { readFragment } from './transport'

/** How often the page says it is there (`trading/script_jobs`, `SILENCE`). */
const HERE_EVERY_MS = 3_000

/** Longer than the app waits for any job: the app is what ends one. */
const PATIENCE_MS = 330_000

async function main(): Promise<void> {
  const found = readFragment(window.location.hash)
  if (found === null) return
  const channel = jobChannel(found.run, found.token, (input, init) => fetch(input, init))
  const here = () => void channel.here().catch(() => undefined)
  here()
  const saying = window.setInterval(here, HERE_EVERY_MS)
  try {
    await answerJob(channel, (message) => runOnWorker(message, undefined, PATIENCE_MS))
  } finally {
    window.clearInterval(saying)
  }
}

void main()
