import type { VoiceTranscriptLine } from '@/lib/agent/voice'
import { cn } from '@/lib/utils'

/**
 * One line of the spoken conversation.
 *
 * Deliberately quieter than a message: it is a record of what was said in the
 * room, not of what the agent decided, and the two are different things even
 * when they describe the same turn.
 */
export function SpokenLine({ line, agentName }: { line: VoiceTranscriptLine; agentName: string }) {
  return (
    <p
      className={cn(
        'border-l-2 border-line-strong pl-3 text-xs leading-relaxed',
        line.role === 'trader' ? 'text-foreground' : 'text-text-2',
        !line.final && 'opacity-60'
      )}
    >
      <span className="mr-1.5 font-medium opacity-70">
        {line.role === 'trader' ? 'You' : agentName}
      </span>
      {line.text}
    </p>
  )
}
