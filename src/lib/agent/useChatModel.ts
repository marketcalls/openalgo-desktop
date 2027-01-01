import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useCallback, useRef, useState } from 'react'
import { agentErrorMessage, agentQueryKeys, setConversationModel } from '@/api/agent'
import { useLastPick } from './useModelChoice'

export interface ChatModel {
  /** The chat's own model, or the one picked for a new chat; null follows the default. */
  own: number | null
  /** What a chat without its own model follows while no model is the default: the last pick. */
  followed: number | null
  /** The model the next turn names; null is the configured default. */
  modelId: number | null
  /** True while a stored chat is being moved. */
  moving: boolean
  /** Why the chat could not be moved. */
  error: string | null
  /** Picks a model. A new chat keeps it until its first turn, a stored one moves now. */
  change: (conversationId: number | null, next: number | null) => void
  /** A stored chat came on screen. */
  open: (modelId: number | null) => void
  /** An empty chat came on screen. */
  startNew: () => void
  /** A turn is asked: a new chat's first one makes the last pick the chat's own model. */
  turnAsked: () => void
}

/**
 * The model of the chat on screen, shared by `/agent` and the chart panel.
 *
 * A chat keeps the model it started on or was moved to, so picking another in
 * one chat, or in another tab, leaves every other chat as it was.
 */
export function useChatModel(): ChatModel {
  const queryClient = useQueryClient()
  const [own, setOwn] = useState<number | null>(null)
  /** True until a new chat's first turn; an opened chat never follows the last pick. */
  const [followsLastPick, setFollowsLastPick] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [lastPick, rememberPick] = useLastPick(null)
  const followed = followsLastPick ? lastPick : null
  /** Counts the chats put on screen, so a slow answer never lands in the next one. */
  const shown = useRef(0)

  const { mutate, isPending } = useMutation({
    mutationFn: ({ id, next }: { id: number; next: number | null; chat: number }) =>
      setConversationModel(id, next),
    onSuccess: (row, { chat }) => {
      void queryClient.invalidateQueries({ queryKey: [...agentQueryKeys.all, 'conversations'] })
      if (shown.current === chat) setOwn(row.model_id ?? null)
    },
    onError: (cause, { chat }) => {
      if (shown.current !== chat) return
      setError(agentErrorMessage(cause, "Could not change this chat's model. Pick it again."))
    },
  })

  const show = useCallback((modelId: number | null, isNew: boolean) => {
    shown.current += 1
    setOwn(modelId)
    setFollowsLastPick(isNew)
    setError(null)
  }, [])

  return {
    own,
    followed,
    modelId: own ?? followed,
    moving: isPending,
    error,
    change: useCallback(
      (conversationId, next) => {
        setError(null)
        if (next !== null) rememberPick(next)
        if (conversationId === null) setOwn(next)
        else mutate({ id: conversationId, next, chat: shown.current })
      },
      [mutate, rememberPick]
    ),
    open: useCallback((modelId) => show(modelId, false), [show]),
    startNew: useCallback(() => show(null, true), [show]),
    turnAsked: useCallback(() => {
      setFollowsLastPick(false)
      setOwn((current) => current ?? followed)
    }, [followed]),
  }
}
