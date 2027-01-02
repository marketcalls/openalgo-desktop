/** Each message gives its exact time: on hover, and after a long press on a touch screen. */

import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { Message } from './Message'
import { LONG_PRESS_MS } from './MessageTime'

const AT = Date.parse('2026-12-13T09:49:42Z')
const EXACT = '13 Dec 2026, 3:19:42 PM IST'

afterEach(() => vi.useRealTimers())

describe('the exact time of a message', () => {
  it.each(['user', 'assistant'] as const)('shows on hover and on a long press: %s', (role) => {
    vi.useFakeTimers()
    const { container } = render(
      <Message message={createAgentMessage(role, 'Funds?', { at: AT })} />
    )
    const message = container.querySelector('[data-message-id]') as HTMLElement
    expect(message).toHaveAttribute('title', EXACT)

    fireEvent.pointerDown(message, { pointerType: 'mouse' })
    act(() => vi.advanceTimersByTime(LONG_PRESS_MS))
    expect(screen.queryByTestId('exact-time')).toBeNull()

    fireEvent.pointerDown(message, { pointerType: 'touch' })
    act(() => vi.advanceTimersByTime(LONG_PRESS_MS))
    expect(screen.getByTestId('exact-time')).toHaveTextContent(EXACT)
    act(() => vi.advanceTimersByTime(10_000))
    expect(screen.queryByTestId('exact-time')).toBeNull()
  })

  it('is not claimed for a stored message that does not say when', () => {
    const { container } = render(
      <Message message={createAgentMessage('user', 'Funds?', { at: null })} />
    )
    expect(container.querySelector('[data-message-id]')).not.toHaveAttribute('title')
  })
})
