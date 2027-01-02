import { readFileSync } from 'node:fs'
import path from 'node:path'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { framesAreShut, WAYS_TO_THE_APP, waysToTheApp } from './appWindow'

const send = () => undefined

/** The frame the look is at, with what this window gives its frames. */
function theFrame(has: object | null): HTMLIFrameElement {
  const frame = document.querySelector('iframe') as HTMLIFrameElement
  Object.defineProperty(frame, 'contentWindow', { value: has })
  return frame
}

describe('a frame in the app window', () => {
  afterEach(() => {
    vi.useRealTimers()
    document.body.replaceChildren()
  })

  it.each([
    ['the bridge itself', { __TAURI_INTERNALS__: {} }, '__TAURI_INTERNALS__'],
    ['its sender', { ipc: { postMessage: send } }, 'ipc.postMessage'],
    ["WebView2's messages", { chrome: { webview: {} } }, 'chrome.webview'],
    [
      "WebKit's handler",
      { webkit: { messageHandlers: { ipc: { postMessage: send } } } },
      'webkit.messageHandlers.ipc.postMessage',
    ],
  ])('is not shut while it has %s', async (_, has, way) => {
    expect(waysToTheApp(has)).toEqual([way])
    const shut = framesAreShut()
    theFrame(has).dispatchEvent(new Event('load'))
    await expect(shut).resolves.toBe(false)
  })

  it('is shut once the guard has taken them away, and leaves nothing behind', async () => {
    const guarded = { chrome: {}, webkit: { messageHandlers: undefined }, ipc: undefined }
    const shut = framesAreShut()
    theFrame(guarded).dispatchEvent(new Event('load'))
    await expect(shut).resolves.toBe(true)
    expect(document.querySelector('iframe')).toBeNull()
  })

  it('is not taken for shut when nobody could look', async () => {
    vi.useFakeTimers()
    const never = framesAreShut()
    theFrame({}) // Its page does not load.
    vi.advanceTimersByTime(5_000)
    await expect(never).resolves.toBe(false)

    const none = framesAreShut()
    theFrame(null).dispatchEvent(new Event('load'))
    await expect(none).resolves.toBe(false)
  })

  it('is looked at the same way in the real windows of CI', () => {
    const real = path.join(process.cwd(), 'src-tauri/examples/window_frame/top.js')
    const list = /const WAYS_TO_THE_APP = \[([^\]]*)\]/.exec(readFileSync(real, 'utf8'))?.[1] ?? ''
    expect([...list.matchAll(/'([^']+)'/g)].map((way) => way[1])).toEqual(WAYS_TO_THE_APP)
  })
})
