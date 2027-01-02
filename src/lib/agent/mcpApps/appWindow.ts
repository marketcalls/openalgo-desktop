/**
 * Desktop: whether a frame in the app window is shut off from the app.
 *
 * The shell takes the window's bridge away from every frame before its page
 * runs (`commands::frames`). That was proven in a real window of each system,
 * but the web view belongs to the trader's computer and changes with its
 * updates, so the page looks for itself before it shows a connector's page:
 * into a frame of OpenAlgo's own, which is given what every frame is given.
 */

/** What a frame must not have. `examples/window_frame/top.js` looks for the same. */
export const WAYS_TO_THE_APP = [
  '__TAURI_INTERNALS__',
  'ipc.postMessage',
  'chrome.webview',
  'webkit.messageHandlers.ipc.postMessage',
]

/** How long the look may take. A frame that does not load proves nothing. */
const PATIENCE_MS = 5_000

/** The ways to the app that a frame still has. */
export function waysToTheApp(frame: object): string[] {
  const at = (way: string) =>
    way.split('.').reduce<unknown>((from, name) => (from as Record<string, unknown>)?.[name], frame)
  return WAYS_TO_THE_APP.filter((way) => at(way) !== undefined)
}

/** True when a frame in this window was seen to have no way to the app. */
export function framesAreShut(): Promise<boolean> {
  return new Promise((done) => {
    const frame = document.createElement('iframe')
    frame.hidden = true
    frame.srcdoc = '<!doctype html><title>OpenAlgo</title>'
    const settle = (shut: boolean) => {
      clearTimeout(timer)
      frame.remove()
      done(shut)
    }
    const timer = setTimeout(() => settle(false), PATIENCE_MS)
    frame.addEventListener('load', () => {
      const within = frame.contentWindow
      try {
        settle(within !== null && waysToTheApp(within).length === 0)
      } catch {
        settle(false)
      }
    })
    document.body.append(frame)
  })
}
