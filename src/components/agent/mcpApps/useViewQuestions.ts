/**
 * What the views of a chat ask the trader: a call set to Ask first, and a link.
 *
 * Desktop: one question is on the screen at a time, whichever view asks and
 * whatever for. Two dialogs over each other would show the lower one's button
 * to the second click of a double click. Each is a question of its own, by its
 * id, so that nothing of the one before it is left when it comes up.
 *
 * A question belongs to the view that asks it: when the view goes (it left its
 * page, its connector was deleted or its views were switched off), its question
 * goes with it, answered with no. And a view cannot keep the trader answering:
 * after two no's in a row it asks nothing more until they open it again. The
 * web has no such bound.
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { RPC_HOST_REFUSED } from '@/lib/agent/mcpApps/bridge'
import { viewAnswered } from '@/lib/agent/mcpApps/strayPress'
import type { PendingAsk, PendingLink } from './McpAppDialogs'

const SILENCED = 'The trader said no, so this view asks nothing more until they open it again.'
const GONE = 'This view is closed.'

/** So many no's in a row end a view's questions. */
const MAX_DECLINES = 2

/** What a view is told of something OpenAlgo or the trader did not allow. */
export function refused(message: string): { code: number; message: string } {
  return { code: RPC_HOST_REFUSED, message }
}

interface Asker {
  /** Why this view may ask nothing, or null. */
  closed: string | null
  declines: number
}

interface Asked {
  by: Asker
  about: 'call' | 'link'
  answer(yes: boolean): void
}

/** The question on the screen, of any view. */
let onScreen: Asked | null = null
let questions = 0

function whyNot(view: Asker): string | null {
  if (view.closed) return view.closed
  if (!onScreen) return null
  if (onScreen.by !== view) return 'The trader is still answering another view.'
  return `The trader is still answering another ${onScreen.about} from this view.`
}

type Shown = { ask?: PendingAsk; link?: PendingLink }

/**
 * The questions of one view.
 *
 * @param onSilenced - The view asked once too often. It is told no from now on.
 */
export function useViewQuestions(onSilenced: () => void) {
  const asker = useRef<Asker>({ closed: null, declines: 0 })
  const [shown, setShown] = useState<Shown>({})

  const put = useCallback(
    (about: Asked['about'], show: (own: Pick<PendingAsk, 'id' | 'answer'>) => Shown) => {
      const view = asker.current
      const why = whyNot(view)
      if (why) return Promise.reject(refused(why))
      return new Promise<boolean>((resolve) => {
        const answer = (yes: boolean) => {
          // A dialog that closes says so again after its button was pressed.
          if (onScreen?.answer !== answer) return
          onScreen = null
          setShown({})
          viewAnswered()
          resolve(yes)
          view.declines = yes ? 0 : view.declines + 1
          if (view.closed || view.declines < MAX_DECLINES) return
          view.closed = SILENCED
          onSilenced()
        }
        onScreen = { by: view, about, answer }
        questions += 1
        setShown(show({ id: questions, answer }))
      })
    },
    [onSilenced]
  )

  useEffect(() => {
    const view = asker.current
    if (view.closed === GONE) view.closed = null
    return () => {
      view.closed ??= GONE
      if (onScreen?.by === view) onScreen.answer(false)
    }
  }, [])

  const ask = useCallback(
    (call: Omit<PendingAsk, 'id' | 'answer'>) =>
      put('call', (own) => ({ ask: { ...call, ...own } })),
    [put]
  )
  const confirmLink = useCallback(
    (url: string) => put('link', (own) => ({ link: { url, ...own } })),
    [put]
  )
  return { ask, confirmLink, pendingAsk: shown.ask ?? null, pendingLink: shown.link ?? null }
}
