import { readFileSync } from 'node:fs'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MOUSE_CHECK_MS, SCROLLBAR_HIDE_MS, showScrollbarsInUse } from './scrollbars'

let stop: () => void
let list: HTMLElement
let row: HTMLElement

/** jsdom lays nothing out: a 200 by 100 box with a 10px bar at the right and a long content. */
function layOut(element: HTMLElement, sizes: Record<string, number>) {
  for (const [name, value] of Object.entries(sizes)) {
    Object.defineProperty(element, name, { value, configurable: true })
  }
}

interface Pointer {
  type?: 'pointermove' | 'pointerover'
  y?: number
  pointerType?: string
  target?: Element
}

function movePointer(
  x: number,
  { type = 'pointermove', y = 50, pointerType = 'mouse', target = list }: Pointer = {}
) {
  const event = new MouseEvent(type, { bubbles: true, clientX: x, clientY: y })
  Object.defineProperty(event, 'pointerType', { value: pointerType })
  target.dispatchEvent(event)
}

const shown = (element: Element) => element.hasAttribute('data-scrolling')

beforeEach(() => {
  vi.useFakeTimers()
  list = document.createElement('div')
  row = document.createElement('div')
  list.append(row)
  document.body.append(list)
  layOut(list, { clientWidth: 190, clientHeight: 100, scrollWidth: 190, scrollHeight: 900 })
  list.getBoundingClientRect = () => new DOMRect(0, 0, 200, 100)
  stop = showScrollbarsInUse()
})

afterEach(() => {
  stop()
  list.remove()
  vi.useRealTimers()
})

describe('showScrollbarsInUse', () => {
  it('shows only the bar of the element that scrolls, then hides it', () => {
    expect(shown(list)).toBe(false)

    list.dispatchEvent(new Event('scroll'))
    expect(shown(list)).toBe(true)
    expect(shown(row)).toBe(false)
    expect(shown(document.documentElement)).toBe(false)

    vi.advanceTimersByTime(SCROLLBAR_HIDE_MS)
    expect(shown(list)).toBe(false)
  })

  it('keeps the bar until the last scroll is over', () => {
    list.dispatchEvent(new Event('scroll'))
    vi.advanceTimersByTime(SCROLLBAR_HIDE_MS - 1)
    list.dispatchEvent(new Event('scroll'))
    vi.advanceTimersByTime(SCROLLBAR_HIDE_MS - 1)
    expect(shown(list)).toBe(true)
    vi.advanceTimersByTime(1)
    expect(shown(list)).toBe(false)
  })

  it("shows the page's own bar when the document scrolls", () => {
    document.dispatchEvent(new Event('scroll'))
    expect(shown(document.documentElement)).toBe(true)
  })

  it('shows the bar as long as the mouse is on it, and not over the content', () => {
    movePointer(100)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(false)

    movePointer(195)
    vi.advanceTimersByTime(SCROLLBAR_HIDE_MS * 5)
    expect(shown(list)).toBe(true)

    movePointer(100)
    vi.advanceTimersByTime(MOUSE_CHECK_MS + SCROLLBAR_HIDE_MS)
    expect(shown(list)).toBe(false)
  })

  it("shows the page's own bar while the mouse is at the edge of the window", () => {
    const page = document.documentElement
    layOut(page, {
      clientWidth: window.innerWidth - 10,
      clientHeight: window.innerHeight,
      scrollWidth: window.innerWidth - 10,
      scrollHeight: 5000,
    })
    // Scrolled far down, so the page's box is above the window.
    page.getBoundingClientRect = () => new DOMRect(0, -4000, window.innerWidth - 10, 5000)
    try {
      movePointer(window.innerWidth - 5, { target: page })
      vi.advanceTimersByTime(SCROLLBAR_HIDE_MS * 5)
      expect(shown(page)).toBe(true)
    } finally {
      for (const own of [
        'clientWidth',
        'clientHeight',
        'scrollWidth',
        'scrollHeight',
        'getBoundingClientRect',
      ]) {
        Reflect.deleteProperty(page, own)
      }
    }
  })

  it('shows a bar at the foot of a list that scrolls sideways', () => {
    layOut(list, { clientWidth: 200, clientHeight: 90, scrollWidth: 900, scrollHeight: 90 })
    movePointer(100, { y: 95 })
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(true)
  })

  it('sees a mouse that only reports that it came over the list', () => {
    movePointer(195, { type: 'pointerover' })
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(true)
  })

  it('sees a mouse that is flicked to the bar and stops there', () => {
    movePointer(100)
    vi.advanceTimersByTime(1)
    movePointer(195)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(true)
  })

  it('shows nothing when the list has scrolled away from under the mouse', () => {
    movePointer(195)
    list.getBoundingClientRect = () => new DOMRect(0, -400, 200, 100)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(false)
  })

  it('hides the bar when the mouse leaves the window from it', () => {
    movePointer(195)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    document.documentElement.dispatchEvent(new Event('pointerleave'))
    vi.advanceTimersByTime(SCROLLBAR_HIDE_MS)
    expect(shown(list)).toBe(false)
  })

  it('shows nothing at the edge of an element that has nothing to scroll', () => {
    layOut(list, { scrollHeight: 100 })
    movePointer(195)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(false)
  })

  it('leaves a finger at the edge alone', () => {
    movePointer(195, { pointerType: 'touch' })
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(false)
  })

  it('leaves no mark and no listener behind when stopped', () => {
    list.dispatchEvent(new Event('scroll'))
    movePointer(195)
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    stop()
    expect(shown(list)).toBe(false)
    list.dispatchEvent(new Event('scroll'))
    movePointer(195)
    movePointer(195, { type: 'pointerover' })
    vi.advanceTimersByTime(MOUSE_CHECK_MS)
    expect(shown(list)).toBe(false)
  })
})

const css = () => readFileSync('src/index.css', 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')

// Neither jsdom nor Chromium draws this: Chromium follows scrollbar-color, and
// Safari's engine styles the page's own bar from <body>, not from the marked <html>.
it("the rule that draws a bar in use also names the page's own bar for Safari", () => {
  const drawn = /([^{}]*)\{\s*background: rgb\(113 122 143 \/ 0\.6\)/.exec(css())?.[1] ?? ''
  const selectors = drawn.split(',').map((selector) => selector.trim())
  expect(selectors).toContain('[data-scrolling]::-webkit-scrollbar-thumb')
  expect(selectors).toContain('[data-scrolling] > body::-webkit-scrollbar-thumb')
})

// Safari 18.2 to 26.1 has scrollbar-width without scrollbar-color, and setting it
// there switches every ::-webkit-scrollbar rule off: no bar would ever hide.
it('thins the bars only where their colour can be set too', () => {
  const outside = css().replace(
    /@supports \(scrollbar-color: auto\) \{(?:[^{}]*\{[^{}]*\})*\s*\}/,
    ''
  )
  expect(outside).not.toBe(css())
  expect(outside).not.toMatch(/scrollbar-width: (?!none)/)
  expect(outside).not.toContain('scrollbar-color')
})

// Chromium copies the select's own rule into the list's window, out of reach of the marks.
it("keeps the bar of a dropdown's list drawn", () => {
  expect(css()).toMatch(/select::-webkit-scrollbar-thumb \{\s*background: rgb\(/)
})
