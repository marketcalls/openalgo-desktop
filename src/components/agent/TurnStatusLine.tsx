import { memo, useEffect, useState } from 'react'
import { useTurnStatus } from '@/lib/agent/liveStatus'
import type { BotLook } from '@/lib/agent/mascot/look'
import { statusPhrases, useRotatingPhrase } from '@/lib/agent/statusPhrase'
import { BotAvatar } from './BotAvatar'
import { WorkingDots } from './WorkingDots'

/** How long the mascot stands before it becomes the working dots. */
export const MASCOT_STANDS_MS = 900
const MASCOT_LEAVES_MS = 240

type Phase = 'mascot' | 'leaving' | 'dots'

function reducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
}

/** The mascot first, then the dots; straight to still dots when motion is reduced. */
function useEntrance(): Phase {
  const [phase, setPhase] = useState<Phase>(() => (reducedMotion() ? 'dots' : 'mascot'))
  useEffect(() => {
    if (phase === 'dots') return
    const timer = setTimeout(
      () => setPhase(phase === 'mascot' ? 'leaving' : 'dots'),
      phase === 'mascot' ? MASCOT_STANDS_MS : MASCOT_LEAVES_MS
    )
    return () => clearTimeout(timer)
  }, [phase])
  return phase
}

interface TurnStatusLineProps {
  /** The running answer whose status this shows. */
  answerId: string
  /** What the bot that answers looks like. */
  look: BotLook
}

/**
 * One line under a running answer: the bot's mascot, which becomes working
 * dots in its colour, and what is being done now in plain words.
 *
 * It reads the answer's status itself, so a status frame re-renders this line
 * and nothing else. Its height never changes, whatever the phrase.
 */
export const TurnStatusLine = memo(function TurnStatusLine({
  answerId,
  look,
}: TurnStatusLineProps) {
  const status = useTurnStatus(answerId)
  const phrase = useRotatingPhrase(statusPhrases(status), answerId)
  const phase = useEntrance()

  return (
    <div
      className="flex h-9 items-center gap-2.5 text-sm text-muted-foreground"
      data-testid="turn-status"
      data-step={status?.step ?? 'thinking'}
    >
      <span className="relative flex h-7 w-7 shrink-0 items-center justify-center">
        {phase === 'dots' ? (
          <span className="status-dots-in flex">
            <WorkingDots color={look.color} size={5} />
          </span>
        ) : (
          <span className={phase === 'leaving' ? 'status-mascot-out flex' : 'mascot-in flex'}>
            <BotAvatar
              color={look.color}
              faceColor={look.face_color}
              shape={look.shape}
              size={28}
              state="thinking"
            />
          </span>
        )}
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
