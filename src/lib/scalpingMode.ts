/**
 * Desktop: the mode a scalping request is for.
 *
 * Telegram, the API or an AI client can switch OpenAlgo between Live and
 * Analyzer while the page still shows the other mode. So a request names the
 * mode its page shows, and the server sends nothing when it is in the other
 * one: a Close of a sandbox position must never become a real order.
 */
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import type { ScalpingMode } from '@/types/scalping'

const MODE_NAME: Record<ScalpingMode, string> = { live: 'Live', analyze: 'Analyzer' }

export function requestMode(shown: AppMode): ScalpingMode {
  return shown === 'analyzer' ? 'analyze' : 'live'
}

/** Shows the page in the mode OpenAlgo is in, and returns what else to tell the trader. */
export type FollowMode = (now: ScalpingMode) => string

export const followStoredMode: FollowMode = (now) => {
  useThemeStore.getState().setAppMode(now === 'live' ? 'live' : 'analyzer')
  return ''
}

/** The mode was changed by Telegram, the API or another window. */
export function switchedElsewhere(now: AppMode): string {
  return `OpenAlgo was switched to ${MODE_NAME[requestMode(now)]} mode, not from this page.`
}

interface ModeRefusal {
  /** The mode OpenAlgo is in. */
  mode: ScalpingMode
  message: string
}

/**
 * The server's refusal of a request that was for `asked` while OpenAlgo is in
 * the other mode, or null for any other failure. The page then follows it
 * (`FollowMode`). The sandbox names its mode in its own refusals too, so one
 * that names the mode asked for is about the order.
 */
export function modeRefusal(e: unknown, asked: ScalpingMode): ModeRefusal | null {
  const answer = (e as { response?: { status?: number; data?: Partial<ModeRefusal> } }).response
  if (answer?.status !== 409) return null
  const { mode, message } = answer.data ?? {}
  if ((mode !== 'live' && mode !== 'analyze') || mode === asked || !message) return null
  return { mode, message }
}
