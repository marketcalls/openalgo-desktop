import { act, renderHook } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { useCardAnswer } from './useCardAnswer'

const ANSWER = 'Q: Which expiry?\nA: Weekly'

function setup(running: boolean) {
  const send = vi.fn()
  const view = renderHook(
    (props: { running: boolean; id: number | null }) =>
      useCardAnswer(props.running, props.id, send),
    { initialProps: { running, id: 7 as number | null } }
  )
  return { send, ...view }
}

describe('useCardAnswer', () => {
  it('sends at once in a chat that is idle', () => {
    const { send, result } = setup(false)
    act(() => result.current(ANSWER))
    expect(send).toHaveBeenCalledExactlyOnceWith(ANSWER)
  })

  it('waits for the turn that asked to end, and is sent once', () => {
    const { send, result, rerender } = setup(true)
    act(() => result.current(ANSWER))
    expect(send).not.toHaveBeenCalled()
    rerender({ running: false, id: 7 })
    rerender({ running: true, id: 7 })
    rerender({ running: false, id: 7 })
    expect(send).toHaveBeenCalledExactlyOnceWith(ANSWER)
  })

  it('never goes into another chat', () => {
    const { send, result, rerender } = setup(true)
    act(() => result.current(ANSWER))
    rerender({ running: false, id: 8 })
    expect(send).not.toHaveBeenCalled()
    rerender({ running: false, id: 7 })
    expect(send).toHaveBeenCalledExactlyOnceWith(ANSWER)
  })
})
