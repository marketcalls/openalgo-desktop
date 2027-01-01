import { useCallback } from 'react'
import { agentErrorMessage, getConversation } from '@/api/agent'
import { hydrateMessages } from './hydrate'
import type { AgentMessage, UseAgentStreamResult } from './useAgentStream'

type Stream = Pick<UseAgentStreamResult, 'rejoin' | 'isIdleIn' | 'setConversation'>

/**
 * Put a stored chat on screen, and follow the answer it is still writing.
 *
 * An answer that ended between the read and the following is in neither, so the
 * chat is then read once more.
 *
 * @param stream - The page's own `useAgentStream`.
 * @param onUnread - Told why, when that second read fails. Must be stable.
 * @returns `(id, loaded, answering)`, for a chat already read.
 */
export function useStoredChat(
  { rejoin, isIdleIn, setConversation }: Stream,
  onUnread: (message: string) => void
): (id: number, loaded: AgentMessage[], answering: boolean) => Promise<void> {
  return useCallback(
    async (id, loaded, answering) => {
      setConversation(id, loaded)
      if (!answering || (await rejoin())) return
      try {
        const detail = await getConversation(id)
        // Not over a chat, or a question, the trader has moved on to meanwhile.
        if (isIdleIn(id)) setConversation(id, hydrateMessages(detail.messages, detail.openRequests))
      } catch (cause) {
        if (isIdleIn(id)) {
          onUnread(
            agentErrorMessage(cause, 'Could not read the answer. Open the chat again to see it.')
          )
        }
      }
    },
    [isIdleIn, onUnread, rejoin, setConversation]
  )
}
