import type { KeyboardEvent } from 'react'

/** The keyboard's focus ring, drawn inside a row that has no gap around it. */
export const ROW_FOCUS = 'outline-ring focus-visible:outline-2 focus-visible:-outline-offset-2'

/**
 * What a click-only row needs to be picked from the keyboard too: spread it on
 * the row's `div`, which keeps its look. For a row that holds no control of its
 * own; one that does needs a real button inside instead.
 *
 * Desktop: on the web such rows answer the mouse alone.
 */
export function pressable(onPress: () => void) {
  return {
    role: 'button',
    tabIndex: 0,
    onClick: onPress,
    onKeyDown: (event: KeyboardEvent) => {
      if (event.key !== 'Enter' && event.key !== ' ') return
      event.preventDefault()
      onPress()
    },
  } as const
}
