import { agentQueryKeys, type MemoryOwner, type UsageBilling } from './agent'
import { webClient } from './client'

const AGENT_API_BASE = '/agent/api'

/**
 * How a call in a bot's journal ended. It ran and succeeded or failed, the risk
 * guard refused it, or its answer was lost (`unknown`); or the trader answered
 * its approval, or never did (`unanswered`), or an automation that trades on
 * its own let it through (`approved_by_automation`). Noticing keeps nothing from a chat
 * that has read text from outside (`kept_nothing`), nor for a bot with an
 * uploaded skill on (`kept_nothing_skill`) or with something from a file
 * (`kept_nothing_file`).
 */
export type JournalOutcome =
  | 'done'
  | 'failed'
  | 'blocked'
  | 'unknown'
  | 'approved'
  | 'approved_by_level'
  | 'approved_by_automation'
  | 'declined'
  | 'unanswered'
  | 'kept_nothing'
  | 'kept_nothing_skill'
  | 'kept_nothing_file'

/** A tool call that changes something, such as an order, or the trader's answer to one. */
export interface JournalCall {
  /** The audit row's id, or the imported call's own. */
  id: number
  at: string
  tool: string
  /** Its arguments on one line, order fields first. */
  line: string
  outcome: JournalOutcome
  /** Whether it ran in the sandbox; null where it reached no account or that is not known. */
  paper: boolean | null
  order_ids: string[]
  /** Null when its chat was deleted. */
  conversation_id: number | null
  chat: string | null
  chat_deleted: boolean
  /** It came with a file: the bot did it on another OpenAlgo. */
  imported: boolean
}

export interface JournalReply {
  /** The message's id. */
  id: number
  at: string
  conversation_id: number
  chat: string | null
  /** The answer on one line, cut to 240 characters. */
  text: string
  tools: string[]
}

/** A day's model calls of one kind and billing, added up. */
export interface JournalSpend {
  kind: 'turn' | 'compaction' | 'memory'
  billing: UsageBilling
  calls: number
  /** Calls with no price, whose cost is not in `cost_usd`. */
  unpriced: number
  input_tokens: number
  output_tokens: number
  cost_usd: number
}

/** One IST day of what a bot did; `next` is null on today. */
export interface BotJournal {
  day: string
  previous: string
  next: string | null
  calls: JournalCall[]
  more_calls: boolean
  replies: JournalReply[]
  more_replies: boolean
  spend: JournalSpend[]
}

export const journalQueryKey = (owner: MemoryOwner, day: string | null) =>
  [...agentQueryKeys.bots(), 'journal', owner, day ?? 'today'] as const

/** A bot's journal for `day` (`YYYY-MM-DD`, IST), or today's when null. */
export async function getBotJournal(owner: MemoryOwner, day: string | null): Promise<BotJournal> {
  const response = await webClient.get<{ data: BotJournal }>(
    `${AGENT_API_BASE}/bots/${owner}/journal`,
    { params: day ? { day } : {} }
  )
  return response.data.data
}
