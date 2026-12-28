import { useThemeStore } from '@/stores/themeStore'
import type { BookMode } from '@/types/trading'
import { toast } from '@/utils/toast'

/** Longer than any one reason, and short enough for a toast. */
const LONGEST = 400

/**
 * What the server said of a failed Close or Close All, whatever the status
 * (web openalgo#2910, `serverMessage` on the Positions page). The advice to
 * check the order book before closing again comes with a 5xx, which
 * `serverSentence` does not pass on: without it a second press could reverse
 * the position.
 *
 * Desktop: Close All names every position still open, so a long message is
 * cut, not hidden.
 *
 * @returns The server's sentence, or `fallback` when there is none, or a
 *   broker's web page or an object came in its place.
 */
export function closeFailure(error: unknown, fallback: string): string {
  const { response } = error as { response?: { data?: { message?: unknown } } }
  const message = response?.data?.message
  if (typeof message !== 'string' || /<\/?[a-z!]/i.test(message)) return fallback
  const said = message.trim()
  if (said.length > LONGEST) return `${said.slice(0, LONGEST - 3)}...`
  return said || fallback
}

/** The mode the server is in, when it refused a close that was meant for the other one. */
function modeOfRefusal(error: unknown): BookMode | null {
  const { response } = error as { response?: { data?: { code?: unknown; mode?: unknown } } }
  const { code, mode } = response?.data ?? {}
  return code === 'mode_changed' && (mode === 'live' || mode === 'sandbox') ? mode : null
}

/**
 * Whether a close was refused because OpenAlgo is in the other mode by now.
 * The trader is told that nothing was closed, and the app shows that mode.
 */
export function toldOfOtherMode(error: unknown, fallback: string): boolean {
  const mode = modeOfRefusal(error)
  if (!mode) return false
  // Not showToast: its messages can be switched off, and this one says that nothing was closed.
  toast.warning(closeFailure(error, fallback))
  useThemeStore.getState().setAppMode(mode === 'live' ? 'live' : 'analyzer')
  return true
}
