import { useEffect } from 'react'
import { type AppMode, onModeChange, useThemeStore } from '@/stores/themeStore'

/**
 * Desktop: calls `onSwitched` when the mode on screen changes and the trader
 * did not switch it on this page (Telegram, the API, an AI client, another
 * window). It is called before the page is drawn in the new mode.
 */
export function useModeSwitchedElsewhere(onSwitched: (now: AppMode) => void): void {
  useEffect(
    () =>
      onModeChange((now) => {
        if (!useThemeStore.getState().isTogglingMode) onSwitched(now)
      }),
    [onSwitched]
  )
}
