import { type QueryClient, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { agentQueryKeys } from '@/api/agent'
import { useSocketContext } from '@/components/socket/SocketProvider'

/** The events `agent/events.rs` pushes; each names what changed, never the data. */
export const AGENT_EVENTS = {
  conversations: 'agent_conversations',
  bots: 'agent_bots',
} as const

function isConversationList(key: readonly unknown[]): boolean {
  return (
    key[0] === agentQueryKeys.all[0] &&
    key[1] === 'conversations' &&
    typeof key[2] === 'object' &&
    key[2] !== null
  )
}

function listen(client: QueryClient) {
  return {
    conversations: () =>
      void client.invalidateQueries({ predicate: (query) => isConversationList(query.queryKey) }),
    bots: () => void client.invalidateQueries({ queryKey: agentQueryKeys.bots() }),
    caughtUp: () => void client.invalidateQueries({ queryKey: agentQueryKeys.all }),
  }
}

/**
 * Keeps the agent's queries current from the server's pushed events, on the
 * app's one Socket.IO connection. Each connect, the first one and every
 * reconnect, asks every agent route again: an event sent while the socket was
 * still opening or was down is not sent twice.
 */
export function useAgentEvents(): void {
  const { socket } = useSocketContext()
  const client = useQueryClient()
  useEffect(() => {
    if (!socket) return
    const on = listen(client)
    socket.on(AGENT_EVENTS.conversations, on.conversations)
    socket.on(AGENT_EVENTS.bots, on.bots)
    socket.on('connect', on.caughtUp)
    return () => {
      socket.off(AGENT_EVENTS.conversations, on.conversations)
      socket.off(AGENT_EVENTS.bots, on.bots)
      socket.off('connect', on.caughtUp)
    }
  }, [socket, client])
}
