import { useEffect, useState } from 'react'
import { contractKey } from '@/lib/positionStrategies'
import type { BookMode, Position } from '@/types/trading'
import { toast } from '@/utils/toast'
import { isOpen } from './usePositionRows'

/** The broker's book as the page last read it. */
export interface PositionBook {
  /** The mode of the positions, or the header's until they are read in it. */
  mode: BookMode
  positions: Position[]
  /** Whether the positions were read since the page opened or the mode changed. */
  read: boolean
  /** When they were last read, or when the page opened or the mode changed. In ms. */
  since: number
  /** The last refresh failed, so the positions are those of `since`. */
  failed: boolean
}

export interface Asked {
  mode: BookMode
}

/** What Close asks about: one contract, whatever its quantity is by the time of the answer. */
export interface CloseOne extends Asked {
  position: Position
  /** Whose part it was pressed on, or null for the whole position. */
  holder: string | null
  /** Desktop: what to say of the running strategies that hold it (lib/trading/runningStrategies). */
  running: string[]
  /** The button it was pressed on, which gets the focus back. */
  from: HTMLElement
}

export function whyClosed({ mode, position }: CloseOne, positions: Position[]): string | null {
  const key = contractKey(position, mode)
  return positions.some((each) => contractKey(each, mode) === key && isOpen(each.quantity))
    ? null
    : `${position.symbol} is already closed. Nothing more was sent.`
}

/** Desktop: for a Close whose question came while another one was open (`useCloseQuestion`). */
export const whyNotAsked = ({ symbol }: Position): string =>
  `${symbol} was not closed, because another question was open. Press Close on it again.`

export const MODE_NAMES: Record<BookMode, string> = { live: 'Live', sandbox: 'Sandbox' }

/** Why the positions a question names may not be what is open now, or null when they are fresh. */
export function whyUnsure({ mode, read, since, failed }: PositionBook): string | null {
  if (failed) {
    const time = new Date(since).toLocaleTimeString('en-IN', {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    })
    return `The positions could not be refreshed since ${time}.`
  }
  return read ? null : `The positions in ${MODE_NAMES[mode]} are not read yet.`
}

interface Question<T> {
  asked: T | null
  open: boolean
  /** What to say of those that came while it was open. */
  late: string[]
}

const NO_QUESTION = { asked: null, open: false, late: [] }
const closed = <T>(question: Question<T>): Question<T> => ({ ...question, open: false })

/**
 * A question before Close. It stays open and follows the book, because Close ends whatever is open
 * by then and an exit must not wait for the fills to stop. Only another mode, or a reason that
 * `whyGone` gives, withdraws it.
 *
 * Desktop: two Closes can be checked at once, so a question can come while one is open. It does not
 * replace that one, as the answer would then go to another position: `ifBusy` is said afterwards.
 */
export function useCloseQuestion<T extends Asked>(
  book: PositionBook,
  whyGone?: (asked: T, positions: Position[]) => string | null
) {
  const [{ asked, open, late }, setQuestion] = useState<Question<T>>(NO_QUESTION)
  const [withdrawn, setWithdrawn] = useState<{ why: string } | null>(null)

  let why: string | null = null
  if (open && asked) {
    why =
      book.mode === asked.mode
        ? (whyGone?.(asked, book.positions) ?? null)
        : `OpenAlgo changed to ${MODE_NAMES[book.mode]} while you were asked about ${MODE_NAMES[asked.mode]}, so nothing was closed.`
  }
  // Set while rendering, so that no frame asks about one mode with the positions of the other.
  if (why) {
    setQuestion(closed)
    setWithdrawn({ why })
  }

  useEffect(() => {
    // Not showToast: its messages can be switched off, and this one says that nothing was closed.
    if (withdrawn) toast.warning(withdrawn.why)
  }, [withdrawn])

  useEffect(() => {
    if (open) return
    for (const each of late) toast.warning(each)
  }, [open, late])

  return {
    asked,
    open,
    ask: (next: T, ifBusy?: string) =>
      setQuestion((now) => {
        if (!now.open) return { asked: next, open: true, late: [] }
        return ifBusy ? { ...now, late: [...now.late, ifBusy] } : now
      }),
    dismiss: () => setQuestion(closed),
    /** Runs `close` once. A dialog that is fading out can still be pressed. */
    confirm: (close: (asked: T) => void) => {
      if (!open || !asked) return
      setQuestion(closed)
      close(asked)
    },
  }
}
