/**
 * Desktop: whose book an answer is.
 *
 * Telegram, the API or an AI client can switch OpenAlgo between Live and
 * Analyzer while a page still shows the other mode, so what was asked for as
 * the Live book can be answered with the sandbox's. A sandbox answer carries
 * mode "analyze"; a Live one carries none, or "live" from the scalping routes.
 */
import type { AppMode } from '@/stores/themeStore'
import type { BookMode } from '@/types/trading'

/** The mode a page shows, as a close and the books name it. */
export function shownMode(appMode: AppMode): BookMode {
  return appMode === 'live' ? 'live' : 'sandbox'
}

export function isBookOf(answer: object, mode: AppMode): boolean {
  const sandbox = (answer as { mode?: string }).mode === 'analyze'
  return sandbox === (mode === 'analyzer')
}

/** `answer`, refused when it is the other mode's, so that it is never kept or shown as this one's. */
export function bookOf<T extends object>(answer: T, mode: AppMode): T {
  if (!isBookOf(answer, mode)) throw new Error('book of the other mode')
  return answer
}
