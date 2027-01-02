/**
 * What a view asks of the trader (the web's file of this name).
 *
 * Desktop: the trader reads all a call sends, not its first 2,000 characters,
 * and a yes waits a moment. A view picks when its question comes up, and could
 * have the trader double-click where the button then appears. So each question
 * is drawn anew, by its id: the moment starts again and the focus is back on
 * the no, also when it takes the place of one just answered.
 */

import { type ReactNode, useEffect, useState } from 'react'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'

/** A call a view made of a tool set to Ask first, waiting for the trader. */
export interface PendingAsk {
  /** This question's own, never that of another one of the view. */
  id: number
  tool: string
  connector: string
  arguments: Record<string, unknown>
  answer(allowed: boolean): void
}

/** A link a view asked to open, waiting for the trader. */
export interface PendingLink {
  /** This question's own, never that of another one of the view. */
  id: number
  url: string
  answer(open: boolean): void
}

/** How long a question shows before its yes can be pressed. */
export const SETTLE_MS = 600

/** Arguments longer than this say how long they are, as the box scrolls. */
const LONG_ARGUMENT_CHARS = 2_000

function argumentsText(value: Record<string, unknown>): string {
  return JSON.stringify(value, null, 2) ?? '{}'
}

/** The yes of a question, once it has been on screen for a moment. */
function SettledAction({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  const [settled, setSettled] = useState(false)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(true), SETTLE_MS)
    return () => clearTimeout(timer)
  }, [])
  return (
    <AlertDialogAction disabled={!settled} onClick={onClick}>
      {children}
    </AlertDialogAction>
  )
}

function AskContent({ pending }: { pending: PendingAsk }) {
  const sent = argumentsText(pending.arguments)
  return (
    <AlertDialogContent>
      <AlertDialogHeader>
        <AlertDialogTitle>
          Allow {pending.connector}'s view to run {pending.tool}?
        </AlertDialogTitle>
        <AlertDialogDescription>
          This tool is set to Ask first. The view sends it to {pending.connector} only, with these
          arguments.
        </AlertDialogDescription>
      </AlertDialogHeader>
      <pre
        dir="ltr"
        className="max-h-48 overflow-auto rounded-md bg-muted p-2 font-mono text-xs whitespace-pre-wrap break-words"
      >
        {sent}
      </pre>
      {sent.length > LONG_ARGUMENT_CHARS && (
        <p className="text-xs text-muted-foreground">
          {sent.length.toLocaleString('en-IN')} characters in all. Scroll to read the rest.
        </p>
      )}
      <AlertDialogFooter>
        <AlertDialogCancel onClick={() => pending.answer(false)}>Decline</AlertDialogCancel>
        <SettledAction onClick={() => pending.answer(true)}>Allow once</SettledAction>
      </AlertDialogFooter>
    </AlertDialogContent>
  )
}

/** Ask first: the trader allows or declines one call a view made, with its arguments in view. */
export function AskToolDialog({ pending }: { pending: PendingAsk | null }) {
  return (
    <AlertDialog open={pending !== null} onOpenChange={(open) => !open && pending?.answer(false)}>
      {pending && <AskContent key={pending.id} pending={pending} />}
    </AlertDialog>
  )
}

function LinkContent({ pending }: { pending: PendingLink }) {
  return (
    <AlertDialogContent>
      <AlertDialogHeader>
        <AlertDialogTitle>Open this link?</AlertDialogTitle>
        <AlertDialogDescription>
          A connector's view wants to open a page outside OpenAlgo in a new tab.
        </AlertDialogDescription>
      </AlertDialogHeader>
      <p dir="ltr" className="rounded-md bg-muted p-2 font-mono text-xs break-all">
        {pending.url}
      </p>
      <AlertDialogFooter>
        <AlertDialogCancel onClick={() => pending.answer(false)}>Cancel</AlertDialogCancel>
        <SettledAction onClick={() => pending.answer(true)}>Open link</SettledAction>
      </AlertDialogFooter>
    </AlertDialogContent>
  )
}

/** A view's link opens in a new tab only once the trader has read where it goes. */
export function OpenLinkDialog({ pending }: { pending: PendingLink | null }) {
  return (
    <AlertDialog open={pending !== null} onOpenChange={(open) => !open && pending?.answer(false)}>
      {pending && <LinkContent key={pending.id} pending={pending} />}
    </AlertDialog>
  )
}
