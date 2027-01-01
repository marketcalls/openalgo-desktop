/**
 * The chat a view or a card is drawn in.
 *
 * Desktop: part of the web's `viewScope.ts`, in a file of its own, so that
 * naming the chat does not load what only a view needs.
 */

import { createContext, useContext } from 'react'

/** The chat views are drawn in. */
export interface ViewHost {
  /** Null until the chat is saved. */
  conversationId: number | null
}

export const ViewHostContext = createContext<ViewHost>({ conversationId: null })

/** The chat views are drawn in. */
export function useViewHost(): ViewHost {
  return useContext(ViewHostContext)
}
