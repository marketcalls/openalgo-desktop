// What the Strategies panel of the charting terminal says about a run that the
// web's does not have to. There a run is a process that stops when the mode
// changes; here it keeps the side it was started on, and where it lives depends
// on the build that serves the page.

import type { RunningStrategy } from '@/api/openscriptRunner'
import { useEdition } from '@/lib/edition'
import { cn } from '@/lib/utils'

const SIDES = {
  live: {
    label: 'Live',
    title: 'Started in live mode: its orders go to your broker',
    look: 'border-ink bg-ink text-on-ink',
  },
  sandbox: {
    label: 'Analyzer',
    title: 'Started in analyzer mode: its orders go to the sandbox',
    look: 'border-dashed border-line-strong text-text-2',
  },
} as const

/**
 * The side one run was started on, which a later switch of mode does not
 * change. Its colours are its own: the app's mode plate follows the look the
 * app is in now, and a Live run would then wear Analyzer's.
 */
export function RunSide({ mode }: { mode: RunningStrategy['mode'] }) {
  const side = mode ? SIDES[mode] : undefined
  if (!side) return null
  return (
    <span
      title={side.title}
      className={cn(
        'inline-flex h-5 shrink-0 items-center rounded-sm border px-1.5 font-mono text-xs leading-4 font-medium tracking-[0.06em] uppercase',
        side.look
      )}
    >
      {side.label}
    </span>
  )
}

/** Where a run lives and what ends it, for the note under the list. */
export function RunLife() {
  const edition = useEdition()
  if (edition === 'server') {
    return (
      <>
        A run lives in the OpenAlgo server, not in this page: closing this page or your browser
        stops nothing, but signing out, or stopping, restarting or updating the server, pauses every
        run and leaves its positions as they are.
      </>
    )
  }
  if (edition === 'desktop') {
    return (
      <>
        A run lives in a hidden window of OpenAlgo, not in this page: leaving this page, or closing
        it in a browser, stops nothing, but closing or quitting OpenAlgo, signing out or restarting
        for an update pauses every run and leaves its positions as they are.
      </>
    )
  }
  // Until the build is known, only what is true of both.
  return (
    <>
      A run does not live in this page: leaving the page stops nothing, but signing out pauses every
      run and leaves its positions as they are.
    </>
  )
}
