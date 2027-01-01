/**
 * The line under a running answer, and the tool steps of an answer shown and
 * hidden (the web's `Message.presence.test.tsx` and `Message.chatLook.test.tsx`).
 */

import { act, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { _resetLiveStatusForTests, putTurnStatus } from '@/lib/agent/liveStatus'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { Message } from './Message'
import { MASCOT_STANDS_MS } from './TurnStatusLine'

afterEach(() => {
  vi.useRealTimers()
  _resetLiveStatusForTests()
})

describe("a running turn's status line", () => {
  it('shows the bot in its colour thinking, then its working dots', () => {
    vi.useFakeTimers()
    const look = { color: '#12ab34', face_color: null, shape: 'star' }
    const empty = createAgentMessage('assistant', '', { streaming: true })
    const { container } = render(<Message message={empty} look={look} />)

    const line = screen.getByTestId('turn-status')
    expect(line).toHaveTextContent('Thinking')
    expect(line.querySelector('svg')).toHaveAttribute('data-mascot-state', 'thinking')
    expect(container.querySelector('[id$="-fill"] stop:nth-child(2)')).toHaveAttribute(
      'stop-color',
      '#12ab34'
    )

    act(() => vi.advanceTimersByTime(MASCOT_STANDS_MS))
    act(() => vi.advanceTimersByTime(300))
    expect(line.querySelector('svg')).toBeNull()
    expect(screen.getByTestId('working-dots').firstElementChild).toHaveStyle({
      backgroundColor: '#12ab34',
    })
  })

  it('thinks from the first moment, in words that change while it says nothing else', () => {
    vi.useFakeTimers()
    render(<Message message={createAgentMessage('assistant', '', { streaming: true })} />)

    const line = screen.getByTestId('turn-status')
    expect(line).toHaveTextContent(/^Thinking$/)

    act(() => vi.advanceTimersByTime(6000))
    expect(line).toHaveTextContent('Thinking it through')
  })

  it('stays for the whole turn, saying what the bot does in plain words', () => {
    vi.useFakeTimers()
    const running = createAgentMessage('assistant', 'Let me check.', {
      streaming: true,
      tools: [{ id: 'a', name: 'get_positions', args: {}, ok: true, result: [] }],
    })
    render(<Message message={running} />)

    act(() => {
      putTurnStatus(running.id, { phrase: 'Looking at your positions', step: 'account' })
      vi.advanceTimersByTime(20)
    })
    const line = screen.getByTestId('turn-status')
    expect(line).toHaveTextContent('Looking at your positions')
    expect(line).not.toHaveTextContent('get_positions')

    act(() => {
      putTurnStatus(running.id, { phrase: '', step: 'writing' })
      vi.advanceTimersByTime(20)
    })
    expect(line).toHaveTextContent('Writing the answer')
  })

  it('is gone once the turn ends', () => {
    render(<Message message={createAgentMessage('assistant', 'Done.', { streaming: false })} />)
    expect(screen.queryByTestId('turn-status')).toBeNull()
  })
})

const REASON = 'Margin is short by 1,200.'
const SAID = `Place order did not go through. ${REASON}`

function answer() {
  return createAgentMessage('assistant', 'Checking your funds.You can buy one lot.', {
    reasoning: 'The trader wants a lot of NIFTY.',
    tools: [
      { id: 'a', name: 'get_funds', args: {}, ok: true, result: [], at: 20 },
      {
        id: 'b',
        name: 'place_order',
        args: {},
        writes: true,
        ok: true,
        failed: true,
        reason: REASON,
        at: 40,
      },
    ],
  })
}

describe('tool calls in a chat', () => {
  it('hides the steps and the reasoning, and keeps a refused order', () => {
    render(<Message message={answer()} showToolCalls={false} />)

    expect(screen.queryByText('Reasoning')).toBeNull()
    expect(screen.queryByTestId('tool-step')).toBeNull()
    expect(screen.getByTestId('failed-action')).toHaveTextContent(SAID)
  })

  // The web says it only while the steps are hidden, and shows this step as completed.
  it('shows the steps and the reasoning when switched on, and still says why an order was refused', () => {
    render(<Message message={answer()} showToolCalls />)

    expect(screen.getByText('Reasoning')).toBeInTheDocument()
    expect(screen.getByLabelText('Get funds · Completed · Tool details')).toBeInTheDocument()
    expect(screen.getByLabelText('Place order · Failed · Tool details')).toBeInTheDocument()
    expect(screen.getByTestId('failed-action')).toHaveTextContent(SAID)
  })

  it('says nothing of an order still on its way, and that it may have gone through once the answer stopped', () => {
    const order = { id: 'a', name: 'place_order', args: {}, writes: true }
    const sending = createAgentMessage('assistant', '', { streaming: true, tools: [order] })
    const { rerender } = render(<Message message={sending} showToolCalls={false} />)
    expect(screen.queryByTestId('failed-action')).toBeNull()

    rerender(<Message message={{ ...sending, streaming: false }} showToolCalls={false} />)
    expect(screen.getByTestId('failed-action')).toHaveTextContent(
      'Place order may or may not have gone through.'
    )
  })

  it('stacks what the bot said before a step and after it as two messages', () => {
    const { container } = render(<Message message={answer()} showToolCalls={false} />)

    const said = [...container.querySelectorAll('p')].map((node) => node.textContent)
    expect(said).toContain('Checking your funds.')
    expect(said).toContain('You can buy one lot.')
  })
})
