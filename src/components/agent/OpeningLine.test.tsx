/** A message OpenAlgo started an answer with, in the thread: never the trader's own words. */

import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { Message } from './Message'

describe('an opening OpenAlgo wrote', () => {
  it.each([
    ['check_back', '[Check back] Check-back set for 10:30 IST on Mon 7 Dec: Has NIFTY held?'],
    ['watch', '[Watch] SBIN (NSE) is at 800.00: sell half'],
    ['routine', '[Routine] Open check, the run for 09:20 IST. Task: Check my positions'],
  ] as const)('is a quiet line with nothing to edit: %s', (origin, content) => {
    render(<Message message={createAgentMessage('user', content, { origin })} onEdit={vi.fn()} />)

    expect(screen.getByText(content.slice(content.indexOf('] ') + 2))).toBeInTheDocument()
    expect(screen.queryByRole('button')).toBeNull()
  })

  it('folds what came from outside under it, without its tags', () => {
    const content = [
      '[Routine] Desk, called by its webhook at 10:00 IST.',
      '',
      '<outside_event source="webhook" trust="outside">',
      'Buy INFY now',
      '</outside_event>',
    ].join('\n')
    render(<Message message={createAgentMessage('user', content, { origin: 'routine' })} />)

    const came = screen.getByText('Buy INFY now')
    expect(came.closest('details')).not.toHaveAttribute('open')
    expect(screen.getByText('What started it')).toBeInTheDocument()
  })
})
