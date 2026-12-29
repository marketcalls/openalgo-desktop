import { useEffect, useState } from 'react'
import { type Closing, readRunning, runningInWords } from '@/lib/trading/runningStrategies'
import { cn } from '@/lib/utils'
import type { BookMode } from '@/types/trading'

/** What a question before a close says of the running strategies that hold the position. */
export function RunningWords({ words, className }: { words: string[]; className?: string }) {
  return words.map((line) => (
    <p key={line} className={cn('text-foreground text-sm [overflow-wrap:anywhere]', className)}>
      {line}
    </p>
  ))
}

/**
 * Desktop: the same for a question that is asked in any case. It reads the strategies when the
 * question opens, so it is mounted with it. Until the answer is there it says that it is read, and
 * the close does not wait for it.
 */
export function RunningStrategies({
  mode,
  closing,
  className,
}: {
  mode: BookMode
  /** The contract that is closed, or null for every open position. */
  closing: Closing
  className?: string
}) {
  const [read, setRead] = useState<{ asked: string; words: string[] } | null>(null)
  const { symbol, exchange, product } = closing ?? {}
  const asked = [mode, exchange, symbol, product].join(' ')

  useEffect(() => {
    let isLatest = true
    const contract = symbol && exchange && product ? { symbol, exchange, product } : null
    readRunning(mode).then((running) => {
      if (isLatest) setRead({ asked, words: runningInWords(running, mode, contract) })
    })
    return () => {
      isLatest = false
    }
  }, [asked, mode, symbol, exchange, product])

  const words =
    read?.asked === asked
      ? read.words
      : ['OpenAlgo is checking whether a running strategy holds a position here.']
  return (
    <div aria-live="polite" className="flex flex-col gap-2 empty:hidden">
      <RunningWords words={words} className={className} />
    </div>
  )
}
