import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import {
  type AnyBot,
  agentQueryKeys,
  type BotListing,
  type BuiltinBot,
  listBots,
} from '@/api/agent'
import { botOf, builtinOf } from './builtinBot'

export interface ChatBot {
  /** The bot of the chat on screen, or of the new chat about to open; null is the built-in bot. */
  botId: number | null
  /** Another bot's chat came on screen. */
  show: (botId: number | null) => void
  /** Every bot, once they are read. */
  listing: BotListing | undefined
  builtin: BuiltinBot
  /** The bot drawn for the chat: the built-in one while a deleted bot's chat is on screen. */
  drawn: AnyBot
  /** The model it is set to: null follows the default, undefined until the bots are read. */
  modelId: number | null | undefined
}

/** The bot of a chat: `/agent` moves between them, the panel beside the chart stays on one. */
export function useChatBot(first: number | null = null): ChatBot {
  const [botId, show] = useState(first)
  const { data: listing } = useQuery({
    queryKey: agentQueryKeys.bots(),
    queryFn: listBots,
    staleTime: 30_000,
  })
  const builtin = builtinOf(listing)
  const bot = botOf(listing, botId)
  return {
    botId,
    show,
    listing,
    builtin,
    drawn: bot ?? builtin,
    modelId: listing === undefined ? undefined : (bot?.model_id ?? null),
  }
}
