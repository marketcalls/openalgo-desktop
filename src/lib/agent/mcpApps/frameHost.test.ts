/**
 * The frame a connector's view runs in: sandboxed with an opaque origin, sent
 * its page once by its own frame page, and closed when it leaves that page.
 */

import { readFileSync } from 'node:fs'
import path from 'node:path'
import { runInNewContext } from 'node:vm'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { AppCall } from './bridge'
import {
  APP_FRAME_SANDBOX,
  createAppIframe,
  FRAME_PAGE,
  FRAME_READY,
  mountAppFrame,
} from './frameHost'

const FRAME_PATH = '/agent/api/apps/7/page/frame'

const CALL: AppCall = {
  tool: { name: 'create_view' },
  input: {},
  result: { content: [] },
  network: { connect: [], resources: [] },
}

function mount() {
  const container = document.createElement('div')
  document.body.appendChild(container)
  const onLeft = vi.fn()
  const onUnsafe = vi.fn()
  const resize = vi.fn()
  const host = mountAppFrame({
    container,
    call: CALL,
    document: '<p>view</p>',
    frameUrl: FRAME_PATH,
    title: 'Draw Diagram',
    height: 200,
    hostContext: { theme: 'light' },
    hostVersion: '1',
    adapter: {
      callRpc: vi.fn(),
      sendMessage: vi.fn(),
      openLink: vi.fn(),
      requestDisplayMode: (mode) => mode,
      resize,
      teardownRequested: vi.fn(),
    },
    onLeft,
    onUnsafe,
  })
  const frame = host.iframe.contentWindow as Window
  const posted = vi.spyOn(frame, 'postMessage').mockImplementation(() => undefined)
  const fromFrame = (data: unknown, source: unknown = frame) =>
    window.dispatchEvent(new MessageEvent('message', { data, source: source as Window }))
  return { container, host, onLeft, onUnsafe, posted, fromFrame, resize }
}

afterEach(() => {
  document.body.innerHTML = ''
})

describe('the frame element', () => {
  it('is sandboxed to scripts and forms only, with no referrer and no permissions', () => {
    const iframe = createAppIframe(document, 'Draw', 10, 'dark')
    expect(iframe.getAttribute('sandbox')).toBe(APP_FRAME_SANDBOX)
    expect(APP_FRAME_SANDBOX.split(' ').sort()).toEqual(['allow-forms', 'allow-scripts'])
    expect(iframe.hasAttribute('allow')).toBe(false)
    expect(iframe.hasAttribute('srcdoc')).toBe(false)
    expect(iframe.getAttribute('referrerpolicy')).toBe('no-referrer')
    expect(iframe.style.height).toBe('80px')
    expect(iframe.style.colorScheme).toBe('dark')
  })

  it("loads OpenAlgo's fixed frame page, never the view's page as a page", () => {
    const { host } = mount()
    expect(host.iframe.getAttribute('src')).toBe(FRAME_PATH)
    expect(host.iframe.getAttribute('sandbox')).toBe(APP_FRAME_SANDBOX)
  })
})

describe("sending the view's page", () => {
  it('sends it once, when its own frame says it listens', () => {
    const { fromFrame, posted } = mount()
    fromFrame({ type: FRAME_READY, ways: [] })
    fromFrame({ type: FRAME_READY, ways: [] })
    expect(posted.mock.calls.filter(([message]) => message?.type === FRAME_PAGE)).toEqual([
      [{ type: FRAME_PAGE, html: '<p>view</p>' }, '*'],
    ])
  })

  it('ignores the same words from any other window', () => {
    const { fromFrame, posted } = mount()
    fromFrame({ type: FRAME_READY, ways: [] }, window)
    fromFrame({ type: FRAME_READY, ways: [] }, null)
    expect(posted).not.toHaveBeenCalled()
  })
})

describe("the frame's own look for a way to the app", () => {
  /** What the frame page in Rust says in a window with these things in it. */
  function saidIn(has: object): unknown[] {
    const source = path.join(process.cwd(), 'src-tauri/src/agent/apps/serving.rs')
    const page = readFileSync(source, 'utf8').split('pub const FRAME_PAGE')[1].split('"#;')[0]
    const script = page.split('<script>')[1].split('</script>')[0]
    const parent = { postMessage: vi.fn() }
    const write = vi.fn()
    let listener = (_event: object) => {}
    const around = {
      ...has,
      parent,
      document: { open: vi.fn(), write, close: vi.fn() },
      addEventListener: (_name: string, run: typeof listener) => {
        listener = run
      },
    }
    runInNewContext(script, { ...around, self: around })
    listener({ source: parent, data: { type: FRAME_PAGE, html: 'view' } })
    return [parent.postMessage.mock.calls[0][0], write.mock.calls.length]
  }

  const send = () => undefined

  it.each([
    ['the bridge itself', { __TAURI_INTERNALS__: {} }, '__TAURI_INTERNALS__'],
    ['its sender', { ipc: { postMessage: send } }, 'ipc.postMessage'],
    ["WebView2's messages", { chrome: { webview: {} } }, 'chrome.webview'],
    [
      "WebKit's handler",
      { webkit: { messageHandlers: { ipc: { postMessage: send } } } },
      'webkit.messageHandlers.ipc.postMessage',
    ],
  ])('finds %s, and the frame takes no page', (_, has, way) => {
    expect(saidIn(has)).toEqual([{ type: FRAME_READY, ways: [way] }, 0])
  })

  it('finds nothing in a browser or behind the guard, and the frame takes its page', () => {
    for (const has of [
      {},
      { chrome: {}, ipc: undefined, webkit: { messageHandlers: undefined } },
    ]) {
      expect(saidIn(has)).toEqual([{ type: FRAME_READY, ways: [] }, 1])
    }
  })

  it.each([
    ['found one', { ways: ['ipc.postMessage'] }],
    ['says nothing of it', {}],
  ])('closes a frame that %s, with no page handed over', (_, said) => {
    const { container, host, onUnsafe, posted, fromFrame } = mount()
    fromFrame({ type: FRAME_READY, ...said })
    fromFrame({ type: FRAME_READY, ways: [] })
    expect(onUnsafe).toHaveBeenCalledOnce()
    expect(posted).not.toHaveBeenCalled()
    expect(container.contains(host.iframe)).toBe(false)
  })
})

describe('a view that leaves its page', () => {
  it('keeps the frame through the frame page and the written page, and closes it on the next', () => {
    const { container, host, onLeft } = mount()
    host.iframe.dispatchEvent(new Event('load'))
    host.iframe.dispatchEvent(new Event('load'))
    expect(onLeft).not.toHaveBeenCalled()
    expect(container.contains(host.iframe)).toBe(true)
    host.iframe.dispatchEvent(new Event('load'))
    expect(onLeft).toHaveBeenCalledOnce()
    expect(container.contains(host.iframe)).toBe(false)
  })
})

describe('the size', () => {
  it('fills its box full screen and goes back to the size the view reported', () => {
    const { host } = mount()
    host.fill(true)
    expect(host.iframe.style.height).toBe('100%')
    host.fill(false)
    expect(host.iframe.style.height).toBe('200px')
  })

  it('goes quiet once destroyed', () => {
    const { host, fromFrame, posted } = mount()
    host.destroy()
    fromFrame({ type: FRAME_READY, ways: [] })
    host.contextChanged({ theme: 'dark' })
    expect(posted).not.toHaveBeenCalled()
  })
})
