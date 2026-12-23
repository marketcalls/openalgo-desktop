import { Info } from 'lucide-react'
import type * as React from 'react'
import { Notice } from '@/components/ui/alert'
import { RULE_LINE } from '@/lib/classes'
import { cn } from '@/lib/utils'

/**
 * A desktop-only note on a page drawn edge to edge: its own band over a
 * hairline, so it sits between the web's bands and panels like one of them.
 * It is not a live region: a screen reader reads it in its place.
 */
export function NoteBand({ className, children, ...props }: React.ComponentProps<'div'>) {
  return (
    <div className={cn('border-b p-3 xl:p-4', RULE_LINE, className)}>
      <Notice tone="neutral" {...props}>
        <Info aria-hidden="true" />
        <div className="max-w-[80ch]">{children}</div>
      </Notice>
    </div>
  )
}
