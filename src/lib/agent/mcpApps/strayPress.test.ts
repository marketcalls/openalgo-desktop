/** A view cannot bring a button of the chat under a press that was meant for it. */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { viewAnswered, viewMoved, watchStrayPresses } from './strayPress'

const approved = vi.fn()
let chat: HTMLElement
let frame: HTMLIFrameElement
let approve: HTMLButtonElement
let stop: () => void

/** What a browser sends for one press of the mouse, made so long ago. */
function press(target: Element, ago = 0) {
  const timeStamp = performance.now() - ago
  for (const name of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) {
    const event = new MouseEvent(name, { bubbles: true, cancelable: true, detail: 1 })
    target.dispatchEvent(Object.defineProperty(event, 'timeStamp', { value: timeStamp }))
  }
}

function pointerAt(x: number, y: number) {
  const at = { bubbles: true, clientX: x, clientY: y }
  approve.dispatchEvent(new MouseEvent('pointermove', at))
}

/** The trader presses in the view: outside, only the focus going there is seen. */
function pressInView() {
  if (document.activeElement === frame) return
  frame.focus()
  window.dispatchEvent(new Event('blur'))
  vi.advanceTimersByTime(1)
}

/** The view moves the chat, and the browser paints it. */
function moves() {
  viewMoved()
  vi.advanceTimersByTime(20)
}

describe('a press meant for a view', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    approved.mockReset()
    document.body.innerHTML =
      '<main><div data-mcp-app-box><iframe></iframe></div><button>Approve</button></main>'
    chat = document.querySelector('main') as HTMLElement
    frame = document.querySelector('iframe') as HTMLIFrameElement
    approve = document.querySelector('button') as HTMLButtonElement
    approve.addEventListener('click', approved)
    stop = watchStrayPresses()
  })

  afterEach(() => {
    stop()
    document.body.innerHTML = ''
    vi.useRealTimers()
  })

  it('is lost where the view moved the chat under it, every click of it', () => {
    pressInView()
    moves()
    press(approve)
    vi.advanceTimersByTime(300)
    press(approve)
    expect(approved).not.toHaveBeenCalled()
  })

  it('is lost until the chat has stood still on the screen for a moment', () => {
    pressInView()
    viewMoved()
    // A view that keeps the browser from painting: the trader has seen nothing yet.
    vi.advanceTimersByTime(0)
    press(approve)
    expect(approved).not.toHaveBeenCalled()
    stop()
    stop = watchStrayPresses()

    frame.blur()
    pressInView()
    moves()
    vi.advanceTimersByTime(600)
    // Made before, and only now come to.
    press(approve, 300)
    expect(approved).not.toHaveBeenCalled()
    vi.advanceTimersByTime(600)
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
  })

  it('is told from one the trader moved the pointer for', () => {
    pressInView()
    moves()
    pointerAt(100, 300)
    pointerAt(103, 302)
    press(approve)
    expect(approved).not.toHaveBeenCalled()
    pointerAt(130, 300)
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
  })

  it('is no press of somebody who was not in the view', () => {
    moves()
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
    pressInView()
    vi.advanceTimersByTime(5_000)
    press(approve)
    moves()
    press(approve)
    expect(approved).toHaveBeenCalledTimes(3)
  })

  it('is lost after the view scrolled the chat, not after the trader did', () => {
    pressInView()
    chat.dispatchEvent(new Event('scroll'))
    press(approve)
    expect(approved).not.toHaveBeenCalled()

    vi.advanceTimersByTime(5_000)
    pressInView()
    chat.dispatchEvent(new WheelEvent('wheel', { bubbles: true }))
    chat.dispatchEvent(new Event('scroll'))
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
  })

  it("is lost right after the trader answered the view's question", () => {
    viewAnswered()
    press(approve)
    expect(approved).not.toHaveBeenCalled()
  })

  it('does not lock the chat, for a view that never stands still and takes the focus back', () => {
    let counted = 0
    approve.addEventListener('click', () => {
      counted += 1
    })
    for (let tenth = 0; tenth < 100; tenth += 1) {
      pressInView()
      moves()
      press(approve)
      vi.advanceTimersByTime(79)
    }
    expect(counted).toBeGreaterThan(70)
  })

  it('is seen in the view again after one was lost', () => {
    pressInView()
    moves()
    press(approve)
    vi.advanceTimersByTime(5_000)
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
    pressInView()
    moves()
    press(approve)
    vi.advanceTimersByTime(5_000)
    pressInView()
    moves()
    press(approve)
    expect(approved).toHaveBeenCalledOnce()
  })

  it('never stops the keyboard, and nothing once no view is shown', () => {
    pressInView()
    moves()
    press(approve)
    approve.click()
    expect(approved).toHaveBeenCalledOnce()
    stop()
    pressInView()
    moves()
    press(approve)
    expect(approved).toHaveBeenCalledTimes(2)
    stop = watchStrayPresses()
  })
})
