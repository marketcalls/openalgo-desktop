// Desktop-only: reads a new bot's proposal from the card the server drew.

import {
  type ProposedAutomation,
  SETUP_PARTS,
  type SetupPart,
  type SetupParts,
  type SetupProposal,
  type SetupValue,
} from '@/api/agentSetup'

/** The `Viz` kind of the card a new bot's proposal is saved from. */
export const BOT_SETUP_VIZ = 'bot_setup'

export const PART_LABELS: Record<SetupPart, string> = {
  name: 'Name',
  description: 'What it does',
  instructions: 'Instructions',
  tools: 'Tools',
  automation: 'First automation',
}

/** The most characters the server keeps of each text. */
export const TEXT_LIMITS = { name: 80, description: 300, instructions: 6000, task: 2000, when: 200 }

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isTexts(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === 'string')
}

function automationOf(value: unknown): ProposedAutomation | undefined {
  if (!isRecord(value)) return undefined
  const { name, task, when, web_search } = value
  if (typeof name !== 'string' || typeof task !== 'string' || typeof when !== 'string') {
    return undefined
  }
  return { name, task, when, web_search: web_search === true }
}

function partsOf(value: Record<string, unknown>): SetupParts {
  const text = (part: SetupPart) => {
    const said = value[part]
    return typeof said === 'string' && said ? said : undefined
  }
  return {
    name: text('name'),
    description: text('description'),
    instructions: text('instructions'),
    tools: isTexts(value.tools) ? value.tools : undefined,
    automation: automationOf(value.automation),
  }
}

/** The chat and the proposal a card holds; null for one this page cannot read whole. */
export function proposalOf(
  spec: Record<string, unknown>
): { conversation: number; proposal: SetupProposal } | null {
  const { conversation, proposal } = spec
  if (typeof conversation !== 'number' || !isRecord(proposal)) return null
  const { id, bot, has, reason, parts } = proposal
  if (typeof id !== 'string' || typeof bot !== 'string' || !isRecord(parts)) return null
  const read = partsOf(parts)
  // A part left off the card could not be judged, so there is no card then.
  if (Object.keys(parts).some((part) => read[part as SetupPart] === undefined)) return null
  return {
    conversation,
    proposal: {
      id,
      bot,
      has: isTexts(has) ? has : [],
      reason: typeof reason === 'string' ? reason : null,
      parts: read,
      answers: {},
    },
  }
}

/** The parts a proposal has, in the card's order. */
export function partsIn(parts: SetupParts): SetupPart[] {
  return SETUP_PARTS.filter((part) => parts[part] !== undefined)
}

/** Whether the trader left nothing to save in a part. */
export function isBlank(value: SetupValue): boolean {
  if (typeof value === 'string') return !value.trim()
  if (Array.isArray(value)) return false
  return !value.name.trim() || !value.task.trim() || !value.when.trim()
}
