/**
 * Desktop: what the Strategies panel says about a run that is up but sends
 * nothing new. The web's panel knows two conditions, running and stopped; the
 * desktop's runner has two more, and a trader has something to do about each.
 */

import type { RunningStrategy } from '@/api/openscriptRunner'

export interface RunCondition {
  /** The row's words, in place of "running" and how long. */
  label: string
  /** What it means and what to do, on hover. */
  title: string
}

/** Why `run` is held up, or null when it is running normally or not at all. */
export function runCondition(run: RunningStrategy | null): RunCondition | null {
  // A Stop whose closing order has not finished leaves the run halted until
  // Stop is pressed again (LOG-02).
  if (run?.state === 'close_pending') {
    return {
      label: 'close pending',
      title:
        'Stop sent a closing order that has not finished. Nothing new is sent. Check your orders, then press Stop again.',
    }
  }
  // An order's answer was lost; exits wait too (NEW-TR-04).
  if (run?.awaiting_confirmation === true) {
    return {
      label: 'order unconfirmed',
      title:
        "An order's answer did not come back, so whether it was placed is not known. Nothing new is sent, this strategy's exits included, until it is. Check your order book.",
    }
  }
  return null
}
