/**
 * What one view is asking the trader: a call set to Ask first, and a link.
 *
 * Desktop: the questions belong to the view that asks them. When it goes (it
 * left its page, its connector was deleted or its views were switched off),
 * they go with it, answered with no.
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { RPC_HOST_REFUSED } from '@/lib/agent/mcpApps/bridge'
import type { PendingAsk, PendingLink } from './McpAppDialogs'

const STILL_ASKING = 'The trader is still answering another call from this view.'
const STILL_LINKING = 'The trader is still answering another link from this view.'

/** What a view is told of something OpenAlgo or the trader did not allow. */
export function refused(message: string): { code: number; message: string } {
  return { code: RPC_HOST_REFUSED, message }
}

type Answer = (yes: boolean) => void

/** The questions of one view, one of each kind at a time. */
export function useViewQuestions() {
  const [pendingAsk, setPendingAsk] = useState<PendingAsk | null>(null)
  const [pendingLink, setPendingLink] = useState<PendingLink | null>(null)
  const waiting = useRef<{ ask: Answer | null; link: Answer | null }>({ ask: null, link: null })

  useEffect(() => {
    const open = waiting.current
    return () => {
      open.ask?.(false)
      open.link?.(false)
    }
  }, [])

  const ask = useCallback((call: Omit<PendingAsk, 'answer'>) => {
    if (waiting.current.ask) return Promise.reject(refused(STILL_ASKING))
    return new Promise<boolean>((resolve) => {
      const answer = (allowed: boolean) => {
        waiting.current.ask = null
        setPendingAsk(null)
        resolve(allowed)
      }
      waiting.current.ask = answer
      setPendingAsk({ ...call, answer })
    })
  }, [])

  const confirmLink = useCallback((url: string) => {
    if (waiting.current.link) return Promise.reject(refused(STILL_LINKING))
    return new Promise<boolean>((resolve) => {
      const answer = (open: boolean) => {
        waiting.current.link = null
        setPendingLink(null)
        resolve(open)
      }
      waiting.current.link = answer
      setPendingLink({ url, answer })
    })
  }, [])

  return { ask, confirmLink, pendingAsk, pendingLink }
}
