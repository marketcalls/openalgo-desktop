import { type AppMode, useThemeStore } from '@/stores/themeStore'

const ANSWER_WITHIN_MS = 5000

/**
 * Live or Analyzer as the server has it now, or null when it cannot be read.
 *
 * Orders go where the server says, and the page's own copy can be a moment
 * behind it: an SDK script, an AI client or Telegram can switch the mode while
 * the page is open. So a question about real orders asks the server, never the
 * copy, and brings the copy up to date with the answer.
 */
export async function readServerMode(): Promise<AppMode | null> {
  try {
    const response = await fetch('/auth/analyzer-mode', {
      credentials: 'include',
      signal: AbortSignal.timeout(ANSWER_WITHIN_MS),
    })
    if (!response.ok) return null
    const answer = await response.json()
    const analyzing = answer?.status === 'success' ? answer.data?.analyze_mode : undefined
    if (typeof analyzing !== 'boolean') return null
    const mode: AppMode = analyzing ? 'analyzer' : 'live'
    const page = useThemeStore.getState()
    if (page.appMode !== mode) page.setAppMode(mode)
    return mode
  } catch {
    return null
  }
}
