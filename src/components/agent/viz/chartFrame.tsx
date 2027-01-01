/**
 * The frame around a chart that has a table view: its Chart and Table switches,
 * and the rows shown in place of a chart that could not be drawn.
 *
 * Desktop: the web's file also holds the loading card of its dashboard library,
 * which the desktop does not ship.
 */

import { Component, type ReactNode } from 'react'
import { cn } from '@/lib/utils'

interface RowsBoundaryProps {
  rows: ReactNode
  children: ReactNode
}

/**
 * Shows the rows in place of a chart that threw, or whose chunk failed to load
 * (a tab left open across an upgrade asks for a chunk the server no longer
 * has), so a chart never takes the page down.
 */
export class RowsBoundary extends Component<RowsBoundaryProps, { failed: boolean }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidCatch(error: unknown) {
    console.error('[agent viz] chart', error)
  }

  render() {
    return this.state.failed ? this.props.rows : this.props.children
  }
}

export function Toggle({
  pressed,
  onClick,
  children,
}: {
  pressed: boolean
  onClick: () => void
  children: string
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={cn(
        'rounded-md border border-border px-2 py-0.5 text-[11px]',
        pressed ? 'bg-muted font-medium text-foreground' : 'text-muted-foreground'
      )}
    >
      {children}
    </button>
  )
}
