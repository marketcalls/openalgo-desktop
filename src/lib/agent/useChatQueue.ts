/**
 * The messages a trader sends while a chat answers, and the turns the server
 * starts in the chat on screen.
 *
 * Each one goes to the server with what the trader chose (steer it into the
 * running turn, queue it, or stop and send), and the server decides from what
 * the turn can take: a message it cannot steer waits, and says why. They are
 * sent one at a time in the order typed, so several in a row are all taken in
 * and in that order.
 *
 * Waiting messages stay on the server, which sends the oldest as the chat's
 * next turn when the answer ends, whether or not this page is still open. What
 * this hook adds is the page's side: the list, and moving the thread on to the
 * turn the server sent, by reopening the chat once {@link showsNextTurn} says
 * that turn is there. A turn another window starts in the chat on screen is
 * followed the same way when the `agent_conversations` event says it started.
 */

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useRef, useState } from 'react'
import {
  agentErrorMessage,
  agentQueryKeys,
  type ConversationDetail,
  deleteQueued,
  getConversation,
  listQueued,
  type QueuedMessage,
  type QueueMessagePayload,
} from '@/api/agent'
import {
  type FollowUpPayload,
  type FollowUpResult,
  restartWithWaiting,
  sendFollowUp,
  steerWaiting,
  type WaitingResult,
} from '@/api/agentFollowUps'
import { useSocketContext } from '@/components/socket/SocketProvider'
import { type AgentAttachment, attachmentPayload } from './attachments'
import { prefillComposer } from './composer'
import type { FollowUp } from './followUp'
import { newestShownQuestion, showsNextTurn } from './nextTurn'
import { AGENT_EVENTS, type ConversationsEvent } from './pageEvents'
import type { AgentMessage } from './useAgentStream'

/** How many times, and how often in ms, the chat is read for the turn the server sent. */
const NEXT_TURN_READS = 40
const NEXT_TURN_READ_MS = 500

const NOTHING_WAITING: QueuedMessage[] = []
const NOTHING_IN_FLIGHT: Promise<unknown> = Promise.resolve()

export const NOT_TAKEN_NOW = 'This answer cannot take a message now. It sends when the answer ends.'

function pause(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

export interface UseChatQueueOptions {
  conversationId: number | null
  /** Whether the chat on screen is answering. */
  running: boolean
  messages: readonly AgentMessage[]
  /** Put the stored chat on screen, following its answer if one runs. */
  reopen: (id: number, detail: ConversationDetail) => void
}

/** Files are not kept by the box, so a message that comes back says they are gone. */
function backInTheBox(reason: string, hadFiles: boolean): string {
  return hadFiles ? `${reason} Your message is back in the box. Attach its files again.` : reason
}

export interface UseChatQueueResult {
  items: QueuedMessage[]
  error: string | null
  /** Send a message while the chat answers, as the trader chose, with the switches it runs with. */
  followUp: (
    text: string,
    options: Omit<QueueMessagePayload, 'message'>,
    followUp: FollowUp,
    attachments?: readonly AgentAttachment[]
  ) => void
  /** A question of this page waits in the chat it was asked in: read both again. */
  readAgain: () => void
  /** Delete a waiting message; `then` runs once the server has, as Edit does to take it back. */
  remove: (item: QueuedMessage, then?: () => void) => void
  /** Steer the first waiting message, or all of them as one, into the running turn. */
  steer: (all: boolean) => void
  /** Stop the running turn and the work it started, then send the first waiting message or all of them. */
  restart: (all: boolean) => void
}

export function useChatQueue({
  conversationId,
  running,
  messages,
  reopen,
}: UseChatQueueOptions): UseChatQueueResult {
  const queryClient = useQueryClient()
  // Kept with its chat, so it is never read in another one.
  const [failure, setFailure] = useState<{ chat: number; text: string } | null>(null)
  const fail = useCallback(
    (chat: number, text: string | null) => setFailure(text === null ? null : { chat, text }),
    []
  )

  const listing = useQuery({
    queryKey: agentQueryKeys.queue(conversationId ?? 0),
    queryFn: () => listQueued(conversationId ?? 0),
    enabled: conversationId !== null,
  })
  const items = conversationId === null ? NOTHING_WAITING : (listing.data ?? NOTHING_WAITING)
  const unread =
    conversationId !== null && listing.isError
      ? agentErrorMessage(listing.error, 'The waiting messages could not be read.')
      : null
  const error = failure !== null && failure.chat === conversationId ? failure.text : unread

  // Read when a turn ends rather than captured when it started, so a message
  // left mid-answer counts.
  const latest = useRef({ conversationId, items, messages, reopen, running })
  useEffect(() => {
    latest.current = { conversationId, items, messages, reopen, running }
  })

  // A page that has gone follows nothing any more.
  useEffect(
    () => () => {
      latest.current = { ...latest.current, conversationId: null }
    },
    []
  )

  const refresh = useCallback(
    (id: number) => queryClient.invalidateQueries({ queryKey: agentQueryKeys.queue(id) }),
    [queryClient]
  )

  // One follow at a time: the queue's next turn also raises the started event.
  const following = useRef(false)
  const followNext = useCallback(
    async (id: number) => {
      if (following.current) return
      following.current = true
      try {
        for (let read = 0; read < NEXT_TURN_READS; read += 1) {
          if (read > 0) await pause(NEXT_TURN_READ_MS)
          if (latest.current.conversationId !== id) break
          // Not over an answer on screen: one that has just ended says so itself.
          if (latest.current.running) continue
          const detail = await getConversation(id).catch(() => null)
          const now = latest.current
          if (now.conversationId !== id) break
          if (now.running || !detail) continue
          const answering = Boolean(detail.conversation.running)
          if (showsNextTurn(detail.messages, answering, newestShownQuestion(now.messages))) {
            now.reopen(id, detail)
            break
          }
        }
      } finally {
        following.current = false
      }
      void refresh(id)
    },
    [refresh]
  )

  const readChat = useCallback(async (id: number) => {
    const detail = await getConversation(id).catch(() => null)
    const now = latest.current
    if (detail && now.conversationId === id && !now.running) now.reopen(id, detail)
  }, [])

  const readAgain = useCallback(() => {
    if (conversationId === null) return
    void refresh(conversationId)
    void readChat(conversationId)
  }, [conversationId, readChat, refresh])

  // The chat a report was written into while the page showed an answer there.
  const reportIn = useRef<number | null>(null)

  const { socket } = useSocketContext()
  useEffect(() => {
    if (!socket) return
    const changed = (payload?: ConversationsEvent) => {
      const now = latest.current
      if (now.conversationId === null || payload?.conversation_id !== now.conversationId) return
      if (payload.written === 'report') {
        if (now.running) reportIn.current = now.conversationId
        else void readChat(now.conversationId)
        return
      }
      if (payload.running !== true || now.running) return
      void followNext(now.conversationId)
    }
    socket.on(AGENT_EVENTS.conversations, changed)
    return () => {
      socket.off(AGENT_EVENTS.conversations, changed)
    }
  }, [socket, followNext, readChat])

  // A turn ending with messages waiting is when the server sends the next.
  // Switching chats also ends the turn on screen; that one is not followed.
  const answeringIn = useRef<number | null>(null)
  useEffect(() => {
    if (running) {
      answeringIn.current = conversationId
      return
    }
    const id = answeringIn.current
    const report = reportIn.current
    answeringIn.current = null
    reportIn.current = null
    if (id === null || id !== latest.current.conversationId) return
    if (latest.current.items.length > 0) void followNext(id)
    else if (report === id) void readChat(id)
  }, [running, conversationId, followNext, readChat])

  // In the order typed: the second of two quick messages must not reach the
  // running turn before the first.
  const sending = useRef<Promise<unknown>>(NOTHING_IN_FLIGHT)
  const inOrder = useCallback(function inOrder<T>(call: () => Promise<T>): Promise<T> {
    const next = sending.current.then(call, call)
    sending.current = next.catch(() => undefined)
    return next
  }, [])

  const followIfStarted = useCallback(
    (id: number, started: boolean) => {
      if (started) void followNext(id)
    },
    [followNext]
  )

  const { mutate: send } = useMutation({
    mutationFn: ({ id, payload }: { id: number; payload: FollowUpPayload }) =>
      inOrder(() => sendFollowUp(id, payload)),
    onSuccess: (result: FollowUpResult, { id }) => {
      fail(id, null)
      queryClient.setQueryData(agentQueryKeys.queue(id), result.queue)
      followIfStarted(id, result.started)
    },
    onError: (cause, { id, payload }) => {
      const reason = agentErrorMessage(cause, 'Could not send that message.')
      fail(id, backInTheBox(reason, payload.attachments !== undefined))
      prefillComposer(payload.message)
      void refresh(id)
    },
  })

  const { mutate: sendWaiting } = useMutation({
    mutationFn: ({
      id,
      item,
      all,
      restart,
    }: {
      id: number
      item: number
      all: boolean
      restart: boolean
    }) =>
      inOrder(() => (restart ? restartWithWaiting(id, item, all) : steerWaiting(id, item, all))),
    onSuccess: (result: WaitingResult, { id, restart }) => {
      queryClient.setQueryData(agentQueryKeys.queue(id), result.data)
      followIfStarted(id, result.started)
      const refused = !restart && !result.steered && !result.started && result.held === null
      fail(id, refused ? NOT_TAKEN_NOW : null)
    },
    onError: (cause, { id }) => {
      fail(id, agentErrorMessage(cause, 'Could not send that message'))
      void refresh(id)
    },
  })

  const { mutate: dropQueued } = useMutation({
    mutationFn: ({ id, item }: { id: number; item: QueuedMessage; then?: () => void }) =>
      deleteQueued(id, item.id),
    onSuccess: (left, { id, then }) => {
      fail(id, null)
      queryClient.setQueryData(agentQueryKeys.queue(id), left)
      then?.()
    },
    onError: (cause, { id }) => {
      fail(id, agentErrorMessage(cause, 'Could not remove that message'))
      void refresh(id)
    },
  })

  const followUp = useCallback(
    (
      text: string,
      options: Omit<QueueMessagePayload, 'message'>,
      choice: FollowUp,
      attachments: readonly AgentAttachment[] = []
    ) => {
      if (conversationId === null) return
      const payload: FollowUpPayload = { ...options, message: text, follow_up: choice }
      if (attachments.length > 0) payload.attachments = attachments.map(attachmentPayload)
      send({ id: conversationId, payload })
    },
    [conversationId, send]
  )

  const remove = useCallback(
    (item: QueuedMessage, then?: () => void) => {
      if (conversationId !== null) dropQueued({ id: conversationId, item, then })
    },
    [conversationId, dropQueued]
  )

  const waiting = useCallback(
    (all: boolean, restart: boolean) => {
      const first = latest.current.items.find((entry) => !entry.steering)
      if (conversationId === null || !first) return
      sendWaiting({ id: conversationId, item: first.id, all, restart })
    },
    [conversationId, sendWaiting]
  )
  const steer = useCallback((all: boolean) => waiting(all, false), [waiting])
  const restart = useCallback((all: boolean) => waiting(all, true), [waiting])

  return { items, error, followUp, readAgain, remove, steer, restart }
}
