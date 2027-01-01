import type { Conversation } from '@/api/agent'
import { STEP_WORDS, useChatStep } from '@/lib/agent/liveStatus'
import { cn } from '@/lib/utils'
import { WorkingDots } from './WorkingDots'

interface RunningLineProps {
  conversation: Conversation
  /** The colour of the chat's bot, for its dots. */
  color: string | null
  /** The current chat: its pressed ground needs text-2 for the 12 px line to read. */
  active: boolean
}

/** While a chat's turn runs: its bot's dots and what is being done, in plain words. */
export function RunningLine({ conversation, color, active }: RunningLineProps) {
  const doing = STEP_WORDS[useChatStep(conversation.id) ?? 'thinking']
  return (
    <span
      className={cn(
        'flex w-full min-w-0 items-center gap-1.5 text-xs leading-none',
        active ? 'text-text-2' : 'text-text-3'
      )}
      data-testid="chat-row-status"
    >
      <WorkingDots color={color} />
      <span className="truncate">
        {conversation.queued ? `${doing} · ${conversation.queued} queued` : doing}
      </span>
    </span>
  )
}
