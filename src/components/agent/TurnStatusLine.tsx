import { memo } from 'react'
import { useTurnStatus } from '@/lib/agent/liveStatus'
import { statusPhrases, useRotatingPhrase } from '@/lib/agent/statusPhrase'
import { WorkingDots } from './WorkingDots'

/**
 * One line under a running answer: working dots, and what is being done now in
 * plain words.
 *
 * It reads the answer's status itself, so a status frame re-renders this line
 * and nothing else. Its height never changes, whatever the phrase.
 *
 * @param answerId - The running answer whose status this shows.
 */
export const TurnStatusLine = memo(function TurnStatusLine({ answerId }: { answerId: string }) {
  const status = useTurnStatus(answerId)
  const phrase = useRotatingPhrase(statusPhrases(status), answerId)

  return (
    <div
      className="flex h-9 items-center gap-2.5 text-sm text-muted-foreground"
      data-testid="turn-status"
      data-step={status?.step ?? 'thinking'}
    >
      <span className="status-dots-in flex shrink-0">
        <WorkingDots size={5} />
      </span>
      <output aria-live="polite" className="min-w-0 truncate">
        {/* Two elements: one holds a single animation, and on one the web's
            phrase never shimmers. */}
        <span key={phrase} className="status-phrase-in">
          <span className="status-sheen">{phrase}</span>
        </span>
      </output>
    </div>
  )
})
