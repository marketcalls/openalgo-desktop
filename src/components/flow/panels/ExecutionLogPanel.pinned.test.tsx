/**
 * The execution log panel, pinned where the audit found the web's behaviour
 * untested: the status pill for every run state, the close button, the empty
 * state, the entry tints and icons, the time format and the counts. In v3 one
 * pill says the state (its dot is the icon) and the counts sit in the header.
 *
 * Pins: F-641 F-642.
 */

import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { ExecutionLogPanel, type ExecutionStatus, type LogEntry } from './ExecutionLogPanel'

function classOf(element: Element | null | undefined) {
  return element?.getAttribute('class') ?? ''
}

describe('F-641 the panel header', () => {
  const states: Array<[ExecutionStatus, string, string]> = [
    ['running', 'Executing...', 'before:bg-text-2'],
    ['started', 'Running in background', 'before:bg-text-2'],
    ['success', 'Completed', 'before:bg-profit'],
    ['error', 'Failed', 'before:bg-loss'],
    ['idle', 'Ready', 'before:bg-text-3'],
  ]

  it.each(states)('%s shows %s with a %s dot', (status, text, dot) => {
    render(<ExecutionLogPanel logs={[]} status={status} onClose={() => {}} />)
    expect(screen.getByText(text)).toHaveClass(dot)
  })

  it('the close button closes the panel', async () => {
    const onClose = vi.fn()
    render(<ExecutionLogPanel logs={[]} status="idle" onClose={onClose} />)
    await userEvent.setup().click(screen.getByRole('button', { name: 'Close execution log' }))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

describe('F-642 the log entries', () => {
  const at = '2026-10-30T09:20:05'

  it('says there are no logs yet and how to get some, with no counts', () => {
    render(<ExecutionLogPanel logs={[]} status="idle" onClose={() => {}} />)
    expect(screen.getByText('No logs yet')).toBeInTheDocument()
    expect(screen.getByText('Click "Run Now" to execute the workflow')).toBeInTheDocument()
    expect(screen.queryByText(/log entries/)).not.toBeInTheDocument()
  })

  it('tints a warning and an error, each level with its own icon', () => {
    const logs: LogEntry[] = [
      { time: at, message: 'Quote received', level: 'info' },
      { time: at, message: 'Spread is wide', level: 'warning' },
      { time: at, message: 'Order rejected: RMS', level: 'error' },
    ]
    render(<ExecutionLogPanel logs={logs} status="error" onClose={() => {}} />)

    const entry = (message: string) => screen.getByText(message).parentElement as HTMLElement
    const info = entry('Quote received')
    expect(classOf(info)).not.toMatch(/bg-(loss|warning)-soft/)
    expect(classOf(info.querySelector('svg'))).toContain('lucide-circle-check')

    const warning = entry('Spread is wide')
    expect(warning).toHaveClass('bg-warning-soft')
    expect(classOf(warning.querySelector('svg'))).toContain('lucide-circle-alert')
    expect(classOf(warning.querySelector('svg'))).toContain('text-warning')

    const error = entry('Order rejected: RMS')
    expect(error).toHaveClass('bg-loss-soft')
    expect(classOf(error.querySelector('svg'))).toContain('lucide-circle-x')
    expect(classOf(error.querySelector('svg'))).toContain('text-loss')
  })

  it('shows the time as 24-hour hh:mm:ss', () => {
    render(
      <ExecutionLogPanel
        logs={[
          { time: '2026-10-30T09:20:05', message: 'Morning', level: 'info' },
          { time: '2026-10-30T15:04:09.123456', message: 'Afternoon', level: 'info' },
        ]}
        status="success"
        onClose={() => {}}
      />
    )
    expect(screen.getByText('09:20:05')).toBeInTheDocument()
    expect(screen.getByText('15:04:09')).toBeInTheDocument()
  })

  // The web's behaviour, carried as is: formatTime's catch, which would show
  // the raw text, never runs, because an unparseable time is an Invalid Date
  // and toLocaleTimeString formats that as the words "Invalid Date" rather
  // than throwing. A bare time of day is unparseable too.
  it.each(['', 'not a time', '09:20:05'])(
    'shows the web\'s "Invalid Date" for the unparseable time %j',
    (time) => {
      render(
        <ExecutionLogPanel
          logs={[{ time, message: 'Quote received', level: 'info' }]}
          status="success"
          onClose={() => {}}
        />
      )
      const shown = screen.getByText('Quote received').parentElement?.firstElementChild
      expect(shown?.textContent).toBe('Invalid Date')
    }
  )

  it('counts the entries and the errors', () => {
    const logs: LogEntry[] = [
      { time: at, message: 'one', level: 'info' },
      { time: at, message: 'two', level: 'error' },
      { time: at, message: 'three', level: 'warning' },
      { time: at, message: 'four', level: 'error' },
    ]
    render(<ExecutionLogPanel logs={logs} status="error" onClose={() => {}} />)
    expect(screen.getByText('4 log entries')).toBeInTheDocument()
    expect(screen.getByText('2 errors')).toBeInTheDocument()
  })

  it('never shows the node an entry came from', () => {
    render(
      <ExecutionLogPanel
        logs={[{ time: at, message: 'Order placed', level: 'info', node: 'node_5' }]}
        status="success"
        onClose={() => {}}
      />
    )
    expect(screen.getByText('Order placed')).toBeInTheDocument()
    expect(screen.queryByText(/node_5/)).not.toBeInTheDocument()
  })
})
