// Desktop-only: what a new bot proposes to be in its setup chat, and the
// trader's answer to each part. The web's bot writes its profile itself.

import { agentQueryKeys } from './agent'
import { webClient } from './client'

/** The parts of a proposal, in the order its card shows them. */
export const SETUP_PARTS = ['name', 'description', 'instructions', 'tools', 'automation'] as const

export type SetupPart = (typeof SETUP_PARTS)[number]

export interface ProposedAutomation {
  name: string
  task: string
  /** When it runs, in words. */
  when: string
  web_search: boolean
}

export interface SetupParts {
  name?: string
  description?: string
  instructions?: string
  /** The tools it would keep, of those it has. */
  tools?: string[]
  automation?: ProposedAutomation
}

export type SetupValue = NonNullable<SetupParts[SetupPart]>

/** What was saved, which the trader may have changed first; or that it was left out. */
export type SetupAnswer = { saved: SetupValue } | 'left'

export interface SetupProposal {
  id: string
  /** What the bot was called when it proposed this. */
  bot: string
  /** The tools it had then. */
  has: string[]
  /** Why text from outside may have asked for it; null where none was read. */
  reason: string | null
  parts: SetupParts
  answers: Partial<Record<SetupPart, SetupAnswer>>
}

// Under the bots' own key: whatever reads the bots again reads this again.
export const setupQueryKey = (conversationId: number) =>
  [...agentQueryKeys.bots(), 'setup', conversationId] as const

const path = (conversationId: number) => `/agent/api/conversations/${conversationId}/setup`

/** The chat's newest proposal; null where it has none, or its bot is gone. */
export async function getSetup(conversationId: number): Promise<SetupProposal | null> {
  const response = await webClient.get<{ data: SetupProposal | null }>(path(conversationId))
  return response.data.data
}

/** Save one part with this value, or leave it out where there is none. */
export async function answerSetup(
  conversationId: number,
  proposal: string,
  part: SetupPart,
  value: SetupValue | null
): Promise<SetupProposal> {
  const answer = value === null ? { action: 'leave' } : { action: 'save', value }
  const response = await webClient.post<{ data: SetupProposal }>(path(conversationId), {
    proposal,
    part,
    ...answer,
  })
  return response.data.data
}
