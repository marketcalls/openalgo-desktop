/**
 * How much of a run is already on the chart.
 *
 * Following an answer again replays it from its first frame, and its chart
 * commands with it. The chart keeps what it was told to draw, through a reload
 * too, so a command drawn once must not be drawn again. One run is remembered,
 * for as long as this window's page session lasts, as the chart's own state is.
 */

const DRAWN_KEY = 'oa-agent-chart-drawn'

interface Drawn {
  runId: string
  commands: number
}

const NOTHING: Drawn = { runId: '', commands: 0 }

function read(): Drawn {
  try {
    const stored = JSON.parse(window.sessionStorage.getItem(DRAWN_KEY) ?? 'null') as Drawn | null
    if (typeof stored?.runId === 'string' && Number.isInteger(stored.commands)) return stored
  } catch {
    // Unreadable or blocked storage: nothing is known to be drawn.
  }
  return NOTHING
}

function write(drawn: Drawn): void {
  try {
    window.sessionStorage.setItem(DRAWN_KEY, JSON.stringify(drawn))
  } catch {
    // Not remembered: following this answer again would draw it again.
  }
}

/** Forget what was drawn, as a turn asked for here begins. */
export function startDrawing(): void {
  if (read().runId) write(NOTHING)
}

/**
 * Whether command number `count` of a run is still to be drawn, noting it as
 * drawn when it is.
 */
export function shouldDraw(runId: string, count: number): boolean {
  const drawn = read()
  if (drawn.runId === runId && count <= drawn.commands) return false
  write({ runId, commands: count })
  return true
}
