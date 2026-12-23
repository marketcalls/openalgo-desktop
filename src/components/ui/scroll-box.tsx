import type * as React from 'react'
import { useScrollStop } from '@/hooks/useScrollStop'
import { cn } from '@/lib/utils'

/**
 * Desktop: a box that scrolls its content and can be scrolled from the
 * keyboard too. The caller's classes say which way it scrolls and how tall it
 * may grow; the outline shows only while the box has the keyboard.
 */
export function ScrollBox({ className, ...props }: React.ComponentProps<'div'>) {
  const scrollStop = useScrollStop<HTMLDivElement>()
  return (
    <div
      className={cn('outline-ring -outline-offset-2 focus-visible:outline-2', className)}
      {...scrollStop}
      {...props}
    />
  )
}
