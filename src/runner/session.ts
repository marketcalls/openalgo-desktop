/**
 * Desktop: one live run from its first request to its end, shared by the two
 * places a run's engine lives: the runner page the desktop opens in a hidden
 * window (`main.ts`) and the engine the server build embeds (`embedded.ts`,
 * QuickJS inside the server process). Both drive the one {@link Driver} over
 * the one transport, so the two hosts cannot drift.
 */

import { Driver, type Loader, RunGone, type RunSpec, type Transport } from './driver'

/** How long a run waits before asking for its history again. */
export const HISTORY_RETRY_MS = 15_000

/** How long a session that is over waits for the app to hear why. */
export const TOLD_WITHIN_MS = 5_000

/** What a host learns about its run as it goes. */
export interface SessionHooks {
  /** The run's spec arrived (the page names its window after it). */
  onSpec?: (spec: RunSpec) => void
  /** History is replayed and the run now executes live bars. */
  onLive?: () => void
  /** A bar, of the replay or live, is about to be executed. */
  beforeBar?: () => void
}

/** Wait for `work`, but no longer than `ms`: an app that never answers must
 * not keep a session that is over from ending. */
async function within(ms: number, work: Promise<void>): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<void>((resolve) => {
    timer = setTimeout(resolve, ms)
  })
  await Promise.race([work, late])
  clearTimeout(timer)
}

/**
 * Load the program, replay history, then run until the app says stop. A
 * failure the run cannot recover from is told to the app as its end, and the
 * session settles only once the app has been told.
 */
export async function runSession(
  transport: Transport,
  engine: () => Promise<Loader>,
  hooks: SessionHooks = {}
): Promise<void> {
  /** Settles once the app knows why the script stopped, if it did. */
  let told: () => Promise<void> = async () => undefined
  try {
    const spec = await transport.spec()
    hooks.onSpec?.(spec)
    const driver = new Driver(transport, await engine(), spec, undefined, hooks.beforeBar)
    told = () => driver.told
    if (!driver.load()) return
    let history = await transport.bars().catch((e: unknown) => {
      if (e instanceof RunGone) throw e
      driver.say(`History could not be read: ${e instanceof Error ? e.message : String(e)}`)
      return null
    })
    while (history === null) {
      await new Promise((r) => setTimeout(r, HISTORY_RETRY_MS))
      history = await transport.bars().catch((e: unknown) => {
        if (e instanceof RunGone) throw e
        return null
      })
    }
    await driver.begin(history)
    hooks.onLive?.()
    await driver.flush()
    await driver.run()
  } catch (e) {
    if (e instanceof RunGone) return
    const message = `The strategy page stopped: ${e instanceof Error ? e.message : String(e)}`
    await within(
      TOLD_WITHIN_MS,
      transport.ended(message).catch(() => undefined)
    )
  } finally {
    await within(TOLD_WITHIN_MS, told())
  }
}
