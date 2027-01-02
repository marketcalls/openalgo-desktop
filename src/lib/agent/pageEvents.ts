import { type QueryClient, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'
import { agentQueryKeys } from '@/api/agent'
import { routineKeys } from '@/api/agentRoutines'
import { useSocketContext } from '@/components/socket/SocketProvider'
import { isStatusStep, putChatStep } from './liveStatus'

/** The events `agent/events.rs` pushes; each names what changed, never the data. */
export const AGENT_EVENTS = {
  conversations: 'agent_conversations',
  bots: 'agent_bots',
  checkBacks: 'agent_check_backs',
  watches: 'agent_watches',
  inbox: 'agent_inbox',
  routines: 'agent_routines',
  channels: 'agent_channels',
  queue: 'agent_queue',
  status: 'agent_status',
} as const

/**
 * What `agent_conversations` carries: the chat, whether a turn runs in it, and
 * `written: 'report'` once an automation's report was written into it outside a turn.
 */
export interface ConversationsEvent {
  conversation_id?: unknown
  running?: unknown
  written?: unknown
}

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
    conversations: (payload?: ConversationsEvent) => {
      if (typeof payload?.conversation_id === 'number' && typeof payload.running === 'boolean') {
        putChatStep(payload.conversation_id, null)
      }
      void client.invalidateQueries({ predicate: (query) => isConversationList(query.queryKey) })
    },
    bots: () => void client.invalidateQueries({ queryKey: agentQueryKeys.bots() }),
    checkBacks: (payload?: { conversation_id?: unknown }) => {
      void client.invalidateQueries({ queryKey: routineKeys.activeCheckBacks() })
      if (typeof payload?.conversation_id !== 'number') return
      void client.invalidateQueries({
        queryKey: agentQueryKeys.checkBacks(payload.conversation_id),
      })
    },
    watches: (payload?: { conversation_id?: unknown }) => {
      void client.invalidateQueries({ queryKey: routineKeys.activeWatches() })
      if (typeof payload?.conversation_id !== 'number') return
      void client.invalidateQueries({ queryKey: agentQueryKeys.watches(payload.conversation_id) })
    },
    inbox: () => void client.invalidateQueries({ queryKey: agentQueryKeys.inbox() }),
    routines: () => void client.invalidateQueries({ queryKey: routineKeys.all() }),
    channels: () => void client.invalidateQueries({ queryKey: agentQueryKeys.channels() }),
    status: (payload?: { conversation_id?: unknown; step?: unknown }) => {
      if (typeof payload?.conversation_id !== 'number' || !isStatusStep(payload.step)) return
      putChatStep(payload.conversation_id, payload.step)
    },
    queue: (payload?: { conversation_id?: unknown }) => {
      if (typeof payload?.conversation_id !== 'number') return
      void client.invalidateQueries({ queryKey: agentQueryKeys.queue(payload.conversation_id) })
      void client.invalidateQueries({ predicate: (query) => isConversationList(query.queryKey) })
    },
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
    socket.on(AGENT_EVENTS.checkBacks, on.checkBacks)
    socket.on(AGENT_EVENTS.watches, on.watches)
    socket.on(AGENT_EVENTS.inbox, on.inbox)
    socket.on(AGENT_EVENTS.routines, on.routines)
    socket.on(AGENT_EVENTS.channels, on.channels)
    socket.on(AGENT_EVENTS.queue, on.queue)
    socket.on(AGENT_EVENTS.status, on.status)
    socket.on('connect', on.caughtUp)
    return () => {
      socket.off(AGENT_EVENTS.conversations, on.conversations)
      socket.off(AGENT_EVENTS.bots, on.bots)
      socket.off(AGENT_EVENTS.checkBacks, on.checkBacks)
      socket.off(AGENT_EVENTS.watches, on.watches)
      socket.off(AGENT_EVENTS.inbox, on.inbox)
      socket.off(AGENT_EVENTS.routines, on.routines)
      socket.off(AGENT_EVENTS.channels, on.channels)
      socket.off(AGENT_EVENTS.queue, on.queue)
      socket.off(AGENT_EVENTS.status, on.status)
      socket.off('connect', on.caughtUp)
    }
  }, [socket, client])
}
