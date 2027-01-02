/**
 * Desktop: no press meant for a view lands in the chat.
 *
 * A view says how high it is, leaves full screen, scrolls the chat and asks its
 * questions, each in the moment it likes. Between the two clicks of a double
 * click it could so bring a button of the chat under the pointer: the Approve
 * of an order. So right after a view moved the chat, a press of a trader whose
 * last one was in the view is lost, and right after the trader answered a
 * view's question too.
 *
 * It never locks the chat, even for a view that never stands still: a pointer
 * that has travelled over the chat since is aimed, the keyboard is left alone,
 * and once presses were lost for a moment the next ones count for a while.
 */

/** How long the chat has to stand still on the screen. */
const SETTLE_MS = 600
/** How long presses count after some were lost. */
const FREE_MS = 3_000
/** More than a hand moves between the clicks of a double click. */
const AIMED_PX = 24
/** A scroll this soon after the trader's wheel, finger or key is theirs. */
const OWN_SCROLL_MS = 1_000

const PRESSES = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'] as const
const VIEW = '[data-mcp-app-box]'

interface Watch {
  /** The trader's last press was in a view, or answered one. */
  inView: boolean
  /** When the chat stood still again on the screen; infinity until it does. */
  movedAt: number
  /** Counts the moves, so that only the last one's paint is waited for. */
  moves: number
  /** Where the pointer was first seen over the chat since, and whether it went on. */
  from: { x: number; y: number } | null
  aimed: boolean
  /** The press going on now is being lost. */
  losing: boolean
  /** When the first of the last lost presses came. */
  lostAt: number
  ownScrollAt: number
}

let watch: Watch | null = null
let views = 0
let leave: (() => void) | null = null

function isInView(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(VIEW) !== null
}

/** A view moved what the trader sees of the chat. */
export function viewMoved(): void {
  const now = watch
  if (!now) return
  now.moves += 1
  const { moves } = now
  now.movedAt = Number.POSITIVE_INFINITY
  now.from = null
  now.aimed = false
  // After the paint: a view that keeps the browser busy does not use the time up unseen.
  requestAnimationFrame(() =>
    setTimeout(() => {
      if (now.moves === moves) now.movedAt = performance.now()
    })
  )
}

/** The trader answered a view's question, and the dialog under the pointer goes. */
export function viewAnswered(): void {
  if (watch) watch.inView = true
  viewMoved()
}

/** Whether this press is lost. It is judged by when it was made, not by when the page got to it. */
function isLost(now: Watch, at: number): boolean {
  const since = at - now.lostAt
  const lost =
    now.inView &&
    !now.aimed &&
    at < now.movedAt + SETTLE_MS &&
    (since < SETTLE_MS || since >= FREE_MS)
  if (lost && since >= FREE_MS) now.lostAt = at
  return lost
}

function start(now: Watch): () => void {
  const ending = new AbortController()
  const on = <K extends keyof WindowEventMap>(name: K, run: (event: WindowEventMap[K]) => void) =>
    window.addEventListener(name, run, { capture: true, signal: ending.signal })

  // All the chat sees of a press in a view is that the focus went there.
  on('blur', () => {
    setTimeout(() => {
      if (isInView(document.activeElement)) now.inView = true
    })
  })
  on('pointermove', (event) => {
    if (isInView(event.target)) return
    now.from ??= { x: event.clientX, y: event.clientY }
    const way = Math.hypot(event.clientX - now.from.x, event.clientY - now.from.y)
    if (way >= AIMED_PX) now.aimed = true
  })
  for (const name of ['wheel', 'touchmove', 'keydown'] as const) {
    on(name, () => {
      now.ownScrollAt = performance.now()
    })
  }
  on('scroll', (event) => {
    if (performance.now() - now.ownScrollAt <= OWN_SCROLL_MS) return
    const scrolled = event.target
    if (!(scrolled instanceof Element || scrolled instanceof Document)) return
    if (scrolled.querySelector(VIEW)) viewMoved()
  })
  for (const name of PRESSES) {
    on(name, (event) => {
      if (isInView(event.target)) return
      if (name === 'pointerdown') {
        now.losing = isLost(now, Math.min(event.timeStamp, performance.now()))
        now.inView = now.losing
        // So that the next press in the view is seen to go there.
        if (now.losing && document.activeElement instanceof HTMLElement)
          document.activeElement.blur()
      }
      // A click without a press of its own is the keyboard's.
      if (!now.losing || (name === 'click' && event.detail === 0)) return
      event.preventDefault()
      event.stopImmediatePropagation()
    })
  }
  return () => ending.abort()
}

/** Watches the presses in the chat for as long as it shows a view. */
export function watchStrayPresses(): () => void {
  views += 1
  if (!watch) {
    watch = {
      inView: false,
      movedAt: Number.NEGATIVE_INFINITY,
      moves: 0,
      from: null,
      aimed: false,
      losing: false,
      lostAt: Number.NEGATIVE_INFINITY,
      ownScrollAt: Number.NEGATIVE_INFINITY,
    }
    leave = start(watch)
  }
  return () => {
    views -= 1
    if (views > 0) return
    leave?.()
    leave = null
    watch = null
  }
}
