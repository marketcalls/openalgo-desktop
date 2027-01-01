/**
 * What a card needs from the chat it is drawn in.
 *
 * Desktop: the web's file also holds the scope of one interactive view.
 */

import { createContext, useContext } from 'react'

/** The chat cards are drawn in. */
export interface ViewHost {
  /** Null until the chat is saved. */
  conversationId: number | null
}

export const ViewHostContext = createContext<ViewHost>({ conversationId: null })

/** The chat cards are drawn in. */
export function useViewHost(): ViewHost {
  return useContext(ViewHostContext)
}
