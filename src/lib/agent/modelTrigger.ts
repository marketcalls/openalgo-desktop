/** What the model menu's button is called, and what its tooltip says. */

import type { ReasoningEffort } from '@/api/agent'
import { reasoningLabel } from './reasoning'

const DEFAULT_MODEL_TITLE = 'Follows the default model set in Agent settings'

/** Whose model a chat follows while the picker's value is null. */
export interface FollowBot {
  /** The bot; absent for the configured default. */
  botName?: string
  /**
   * The model the chat follows: the bot's own, else, while no model is the
   * default, the one last picked; null for the configured default.
   */
  modelId: number | null
}

/** What the trigger is called; the thinking level only where this menu sets it. */
export function triggerLabel(
  label: string,
  onPlan: boolean,
  effort: ReasoningEffort | null
): string {
  const model = onPlan ? `Model ${label}, on your ChatGPT plan` : `Model ${label}`
  return effort === null
    ? `${model}. Change it.`
    : `${model}, thinking ${reasoningLabel(effort)}. Change either.`
}

/** Whose choice the model is. */
export function triggerTitle(
  onPlan: boolean,
  follow: FollowBot | undefined,
  followsDefault: boolean,
  value: number | null
): string | undefined {
  if (onPlan)
    return 'The next turn runs on your ChatGPT Plus or Pro plan rather than on API credits.'
  if (follow?.botName)
    return value === null ? `Uses ${follow.botName}'s model` : "This chat's own model"
  if (followsDefault) {
    return value === null ? DEFAULT_MODEL_TITLE : "This bot's own model, whatever the default is"
  }
  return undefined
}
