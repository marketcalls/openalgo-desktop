/**
 * The trader's answer to a question card, sent as their next message.
 *
 * A card can be answered while the turn that asked is still ending; sent then,
 * the chat would refuse it. The answer is kept for the chat it came from and
 * sent once that chat is open and idle. It is never sent into another chat.
 *
 * The card's half of the web's `useNextTurns`.
 */

import { useCallback, useEffect, useRef } from 'react'

export function useCardAnswer(
  running: boolean,
  conversationId: number | null,
  send: (text: string) => void
): (text: string) => void {
  const kept = useRef(new Map<number | null, string>())
  useEffect(() => {
    if (running) return
    const due = kept.current.get(conversationId)
    if (due === undefined) return
    kept.current.delete(conversationId)
    // react-doctor-disable-next-line react-doctor/no-pass-data-to-parent -- sent when the turn on screen ends, which reaches this hook only as `running`; the entry is deleted first, so it is sent once
    send(due)
  }, [running, conversationId, send])

  return useCallback(
    (text: string) => {
      if (running) kept.current.set(conversationId, text)
      else send(text)
    },
    [running, conversationId, send]
  )
}
