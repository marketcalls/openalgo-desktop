import { Clock, Eye, type LucideIcon, Repeat2 } from 'lucide-react'
import type { MessageOrigin } from '@/api/agent'
import { openingParts } from '@/lib/agent/openings'
import { cn } from '@/lib/utils'
import { ExactTimeLine, type useExactTime } from './MessageTime'

const OPENING_ICONS: Record<MessageOrigin, LucideIcon> = {
  check_back: Clock,
  routine: Repeat2,
  watch: Eye,
}

interface OpeningLineProps {
  id: string
  origin: MessageOrigin
  content: string
  time: ReturnType<typeof useExactTime>
  className?: string
}

/**
 * The message OpenAlgo started an answer with, drawn as a quiet line across
 * the thread and never as the trader's own words; what came from outside with
 * it is folded under it.
 */
export function OpeningLine({ id, origin, content, time, className }: OpeningLineProps) {
  const Icon = OPENING_ICONS[origin]
  const { line, detail } = openingParts(origin, content)
  return (
    <div
      className={cn('px-4 text-xs text-muted-foreground', className)}
      data-message-id={id}
      {...time.props}
    >
      <div className="flex items-start justify-center gap-1.5">
        <Icon className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden />
        <span className="min-w-0 break-words">{line}</span>
      </div>
      {detail ? (
        <details className="mx-auto mt-1 max-w-[85%]">
          <summary className="cursor-pointer text-center">What started it</summary>
          <pre className="mt-1 max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-md bg-muted/60 p-2 font-mono text-[11px]">
            {detail}
          </pre>
        </details>
      ) : null}
      <ExactTimeLine text={time.shown} className="mt-1 text-center" />
    </div>
  )
}
