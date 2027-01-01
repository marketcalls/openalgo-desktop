import { cn } from '@/lib/utils'

const DELAYS_MS = [0, 200, 400] as const

/** Three dots in the text's colour, pulsing in turn while a chat is answering. */
export function WorkingDots({ size = 4, className }: { size?: number; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn('inline-flex items-center', className)}
      style={{ gap: size * 0.75 }}
      data-testid="working-dots"
    >
      {DELAYS_MS.map((delay) => (
        <span
          key={delay}
          className="working-dot rounded-full bg-current"
          style={{ width: size, height: size, animationDelay: `${delay}ms` }}
        />
      ))}
    </span>
  )
}
