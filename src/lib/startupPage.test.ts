import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The start-up page of the app window (src-tauri/bootstrap): plain HTML, CSS
// and JavaScript from the bundle, shown while the local server starts or when
// it could not start or open the data folder.

const read = (path: string) => readFileSync(resolve(process.cwd(), path), 'utf8')
const HTML = read('src-tauri/bootstrap/index.html')
const CSS = read('src-tauri/bootstrap/startup.css')
const SCRIPT = read('src-tauri/bootstrap/startup.js')

/** The custom properties of the first block that opens with `selector`. */
function roles(css: string, selector: string): Map<string, string> {
  const start = css.indexOf(selector)
  const body = css.slice(css.indexOf('{', start) + 1, css.indexOf('}', start))
  return new Map([...body.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2]]))
}

async function open(status: Record<string, unknown>) {
  const invoke = vi.fn().mockResolvedValue(status)
  vi.stubGlobal('__TAURI_INTERNALS__', { invoke })
  document.body.innerHTML = HTML.slice(HTML.indexOf('<main'), HTML.indexOf('</main>') + 7)
  // The page's own script, as the window runs it.
  new Function(SCRIPT)()
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('startup_status'))
  await Promise.resolve()
}

const byId = (id: string) => document.getElementById(id) as HTMLElement
/** By the computed style: a display rule in the page's CSS beats the hidden attribute. */
const shown = (id: string) => getComputedStyle(byId(id)).display !== 'none'

beforeEach(() => {
  const style = document.createElement('style')
  style.textContent = CSS
  document.head.append(style)
})

afterEach(() => {
  document.head.querySelector('style')?.remove()
  document.body.innerHTML = ''
  vi.unstubAllGlobals()
})

describe('the start-up page', () => {
  it('offers nothing to press while OpenAlgo is starting', async () => {
    await open({ state: 'starting' })
    expect(document.querySelector('h1')).toHaveTextContent('OpenAlgo is starting')
    expect(shown('actions')).toBe(false)
  })

  it('offers another port when the port is taken', async () => {
    await open({ state: 'port_in_use', port: 5000, message: 'Port 5000 is already in use.' })
    expect(document.querySelector('h1')).toHaveTextContent('OpenAlgo could not start')
    expect(byId('message')).toHaveTextContent('Port 5000 is already in use.')
    expect(shown('actions')).toBe(true)
    expect(byId('port')).toHaveValue(5000)
  })

  it('offers no retry when the data folder was not opened', async () => {
    await open({ data_refused: 'This data was written by a newer version of OpenAlgo Desktop.' })
    expect(document.querySelector('h1')).toHaveTextContent('OpenAlgo could not open your data')
    expect(shown('actions')).toBe(false)
  })

  it.each([
    ['light', ':root', ':root {\n  --radius'],
    ['dark', '@media (prefers-color-scheme: dark) {\n  :root', '.dark {'],
  ])("uses the app's own colours in the %s look", (_look, page, app) => {
    const css = CSS.slice(CSS.indexOf(page))
    const mine = roles(css, ':root')
    const theirs = roles(read('src/index.css'), app)
    expect(mine.size).toBe(10)
    for (const [name, value] of mine) expect(`${name} ${value}`).toBe(`${name} ${theirs.get(name)}`)
  })
})
