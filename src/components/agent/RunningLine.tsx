import type { Conversation } from '@/api/agent'
import { STEP_WORDS, useChatStep } from '@/lib/agent/liveStatus'
import { WorkingDots } from './WorkingDots'

/** While a chat's turn runs: what is being done in it, in plain words, in the list of chats. */
export function RunningLine({ conversation }: { conversation: Conversation }) {
  const doing = STEP_WORDS[useChatStep(conversation.id) ?? 'thinking']
  return (
    <span
      className="flex w-full min-w-0 items-center gap-1.5 text-[11px] leading-none text-foreground/80"
      data-testid="chat-row-status"
    >
      <WorkingDots />
      <span className="truncate">
        {conversation.queued ? `${doing} · ${conversation.queued} queued` : doing}
      </span>
    </span>
  )
}
