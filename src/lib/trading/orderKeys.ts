/**
 * Which arrow key presses on the scalping page are orders.
 *
 * The page listens on the window, so every arrow pressed anywhere on it is a
 * candidate for a market order. An arrow that moves something else (the
 * highlight of an open list, a tab, a scrolling table) must never be one as
 * well: a trader choosing a strike with the keyboard sold the strike being
 * left. The web leaves out only fields and closed dropdowns.
 */
import { chartMayTakeKey } from './drawingKeys'

/** Controls that move with the arrow keys while focus is on them. */
const MOVES_WITH_ARROWS =
  '[role="combobox"], [role="option"], [role="tab"], [role="radio"], [role="slider"], ' +
  '[role="separator"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"]'

/** Boxes the arrow keys scroll once focus is on the box itself (useScrollStop). */
const SCROLL_STOP = '[data-slot="table-container"], [data-slot="scroll-area-viewport"]'

type ArrowPress = Pick<
  KeyboardEvent,
  'target' | 'defaultPrevented' | 'altKey' | 'ctrlKey' | 'metaKey' | 'shiftKey'
>

/**
 * Whether an arrow press may place an order: nothing else has used the key, it
 * is pressed alone (Alt and Left is Back on Windows), no list, menu or dialog
 * is open, and focus is not on something the arrows move or scroll.
 */
export function arrowMayTrade(e: ArrowPress): boolean {
  if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return false
  if (!chartMayTakeKey(e)) return false
  const target = e.target as Element | null
  return !target?.closest?.(MOVES_WITH_ARROWS) && !target?.matches?.(SCROLL_STOP)
}
