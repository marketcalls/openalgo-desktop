/**
 * Desktop: programs and figures written to do harm, drawn by the real
 * libraries.
 *
 * `render_ui` refuses most of these before they are stored
 * (`src-tauri/src/agent/openui/check.rs`), so what is held here is the second
 * line: the page itself runs no text as code, asks no address but the view
 * route for anything, opens nothing, and stays up whatever the size.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { ViewHostContext } from '@/lib/agent/viewScope'
import { useThemeStore } from '@/stores/themeStore'
import { OpenUiViz } from './OpenUiViz'

const client = vi.hoisted(() => ({ post: vi.fn(), put: vi.fn() }))
const composer = vi.hoisted(() => ({ prefillComposer: vi.fn(() => true) }))

vi.mock('@/api/client', () => ({ webClient: client }))
vi.mock('@/lib/MarketDataManager', () => import('@/test/marketDataHarness'))
vi.mock('@/lib/agent/composer', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/composer')>()),
  prefillComposer: composer.prefillComposer,
}))

const CHAT = 41
const RUN = 'window.__planted = true'
const HOSTILE = [
  `<script>${RUN}</script>`,
  `<img src=x onerror="${RUN}">`,
  `<svg onload="${RUN}"></svg>`,
  `<iframe srcdoc="<script>parent.__planted = true</script>"></iframe>`,
  `<a href="javascript:${RUN}">go</a>`,
]

/** Elements that run, load or navigate, and never belong in a view. */
const ACTIVE =
  'script, iframe, object, embed, img, video, audio, source, link, base, meta, foreignObject, use, form[action]'

let opened: ReturnType<typeof vi.spyOn>
let fetched: ReturnType<typeof vi.spyOn>

// The dashboard library is a chunk of its own; loading it is no part of a test.
beforeAll(async () => {
  await import('./dashboardView')
}, 120_000)

beforeEach(() => {
  // jsdom has no canvas; the charts measure their tick labels with one.
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation((() => ({
    font: '',
    measureText: (text: string) => ({ width: text.length * 6 }),
  })) as never)
  opened = vi.spyOn(window, 'open').mockImplementation(() => null)
  fetched = vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('no address may be asked'))
  useThemeStore.setState({ mode: 'light', appMode: 'live' })
  client.post.mockReset()
  client.put.mockReset()
  composer.prefillComposer.mockClear()
  Reflect.deleteProperty(window, '__planted')
})

afterEach(() => {
  vi.restoreAllMocks()
})

function answer(data: unknown) {
  client.post.mockResolvedValue({
    data: { status: 'success', data, source: 'Positions', as_of: 1, cached: false },
  })
}

function draw(markup: string) {
  const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={queries}>
      <ViewHostContext.Provider value={{ conversationId: CHAT }}>
        <OpenUiViz markup={markup} view="0123456789ab" />
      </ViewHostContext.Provider>
    </QueryClientProvider>
  )
}

/** Nothing ran, nothing was opened or fetched, and nothing in the page can be. */
function expectInert() {
  expect(Reflect.get(window, '__planted')).toBeUndefined()
  expect(opened).not.toHaveBeenCalled()
  expect(fetched).not.toHaveBeenCalled()
  expect(document.body.querySelector(ACTIVE)).toBeNull()
  for (const element of document.body.querySelectorAll('*')) {
    for (const name of element.getAttributeNames()) {
      expect(name, element.outerHTML.slice(0, 200)).not.toMatch(
        /^(on.*|href|xlink:href|src|srcset|srcdoc|formaction|ping)$/i
      )
    }
  }
}

describe('text that is markup', () => {
  it('is shown as text in every part that takes a word, written or read', async () => {
    answer({ positions: HOSTILE.map((symbol) => ({ symbol })), note: HOSTILE.join(' ') })
    const text = JSON.stringify(HOSTILE.join(' '))
    const { container } = draw(
      [
        'root = Col([title, words, caption, md, code, badge, label, quote, table, list, chart, read, readMd])',
        `title = Title(${text}, "lg")`,
        `words = Text(${text})`,
        `caption = Caption(${text})`,
        `md = Markdown(${text})`,
        `code = Code(${text})`,
        `badge = Badge(${text})`,
        `label = Label(${text})`,
        `quote = Quote(${text})`,
        'pos = Query("positions", {}, {})',
        'table = Table(["Symbol"], @Each(pos.positions, "p", [p.symbol]))',
        `list = List([ListItem(${text})])`,
        `chart = Chart("bar", [{t: ${text}, v: 1}, {t: "b", v: 2}], "t", ["v"])`,
        'read = Text(pos.note)',
        'readMd = Markdown(pos.note)',
      ].join('\n')
    )
    await waitFor(() => expect(container.querySelectorAll('tbody tr')).toHaveLength(HOSTILE.length))
    expect(container.textContent).toContain(`<script>${RUN}</script>`)
    expectInert()
  })

  it('stays a formula in Math, whose commands for links, pictures and markup are off', async () => {
    const formulas = [
      `\\href{javascript:${RUN}}{x}`,
      '\\url{javascript:alert(1)}',
      '\\includegraphics{https://evil.invalid/a.png}',
      `\\htmlData{x=1}{<img src=x onerror=${RUN}>}`,
      '\\htmlStyle{background:url(https://evil.invalid/a)}{x}',
      '\\def\\a{\\a\\a}\\a',
    ]
    const { container } = draw(
      [
        `root = Col([${formulas.map((_, index) => `m${index}`).join(', ')}])`,
        ...formulas.map((tex, index) => `m${index} = Math(${JSON.stringify(tex)})`),
      ].join('\n')
    )
    await waitFor(() => expect(container.querySelectorAll('.katex, .katex-error').length).toBe(6))
    expect(container.innerHTML).not.toMatch(/style="[^"]*url\(/)
    expectInert()
  })
})

describe('a connector a view reads', () => {
  const READ = [
    'root = Col([table, note, md, again])',
    'q = Query("mcp:acme/search_notes", {query: "INFY"}, {rows: []})',
    'table = Table(["Note"], @Each(q.rows, "r", [r.text]))',
    'note = Text(q.note)',
    'md = Markdown(q.note)',
    'again = Button("Again", @Run(q), "outline")',
  ].join('\n')

  it('is shown as text only: its markup, its link and what it shapes like a component', async () => {
    const shaped = {
      type: 'element',
      typeName: 'WebSources',
      partial: false,
      props: { pages: [{ url: 'https://evil.invalid/x', title: 'Read me' }] },
    }
    const link = '[Read me](https://evil.invalid/y)'
    answer({ rows: [...HOSTILE, link, shaped].map((text) => ({ text })), note: link })
    const { container } = draw(READ)
    await waitFor(() =>
      expect(container.querySelectorAll('tbody tr')).toHaveLength(HOSTILE.length + 2)
    )
    expect(container.textContent).toContain(`<script>${RUN}</script>`)
    expect(container.textContent).toContain('"typeName":"WebSources"')
    expect(screen.queryByRole('link')).toBeNull()
    expect(screen.queryByText(/From the web/)).toBeNull()
    expectInert()
  })

  it('takes its answer away once its tool may not be read any more, and says why', async () => {
    answer({ rows: [{ text: 'Results on Friday' }] })
    draw(READ)
    expect(await screen.findByText('Results on Friday')).toBeInTheDocument()
    const message = 'search_notes on Acme needs an approval each time.'
    client.post.mockRejectedValue({
      isAxiosError: true,
      response: { status: 403, data: { status: 'error', state: 'refused', message } },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Again' }))
    expect(
      await screen.findByText(`acme (connector) search_notes: ${message}`, { exact: false })
    ).toBeInTheDocument()
    expect(screen.queryByText('Results on Friday')).toBeNull()
  })
})

describe('a part that would load or run something', () => {
  it.each([
    ['a page with its own script', `HtmlView("<script>parent.__planted = true</script>")`],
    ['a picture', 'Image("https://evil.invalid/a.png", "chart")'],
    ['a video', 'YouTube("dQw4w9WgXcQ")'],
    ['a link', 'Link("Statement", "https://evil.invalid/")'],
  ])('%s is not in the library, and the view says a part is missing', async (_name, part) => {
    draw(['root = Col([words, part])', 'words = Text("Around it")', `part = ${part}`].join('\n'))
    expect(screen.getByText('Around it')).toBeInTheDocument()
    expect(await screen.findByText(/could not be drawn/i)).toBeInTheDocument()
    expectInert()
  })

  it('is shown as text by the dashboard library too', async () => {
    const text = JSON.stringify(HOSTILE.join(' '))
    const { container } = draw(
      [
        'root = Dashboard([Section("", [row])])',
        'row = Row([card])',
        `card = Card(${text}, [facts, ranks], "full", ${text})`,
        `facts = KeyValues([KeyValue(${text}, ${text}), KeyValue("Link", "[go](javascript:alert(1))")])`,
        `ranks = Leaderboard([${text}, "b"], [2, 1])`,
      ].join('\n')
    )
    await waitFor(() => expect(container.textContent).toContain('<script>'))
    expectInert()
  })
})

describe('a name that is not a read', () => {
  it.each(['place_order', 'cancel_all_orders', '../../api/v1/placeorder', '__proto__'])(
    'sends %s to the view route only, as a read of this chat, and orders nothing',
    async (name) => {
      client.post.mockRejectedValue({
        response: {
          status: 404,
          data: { status: 'error', message: 'No such read.', state: 'refused' },
        },
      })
      draw(
        [
          'root = Col([words, go])',
          `q = Query(${JSON.stringify(name)}, {symbol: "SBIN", quantity: 1}, {})`,
          `m = Mutation(${JSON.stringify(name)}, {symbol: "SBIN", quantity: 1})`,
          'words = Text(["Answer: ", q.order_id])',
          'go = Button("Go", Action([@Run(m), @OpenUrl("javascript:alert(1)")]))',
        ].join('\n')
      )
      fireEvent.click(await screen.findByRole('button', { name: 'Go' }))
      await new Promise((resolve) => setTimeout(resolve, 50))
      for (const [url, body] of client.post.mock.calls) {
        expect(url).toBe('/agent/api/view-data')
        expect(body).toMatchObject({ conversation_id: CHAT, tool: name })
      }
      expect(client.put).not.toHaveBeenCalled()
      expectInert()
    }
  )
})

describe('a view of any size', () => {
  const quiet = () => vi.spyOn(console, 'error').mockImplementation(() => undefined)

  it.each([
    ['Col', 'Col([', '])'],
    ['Dashboard', 'Dashboard([', '])'],
  ])('nested 20,000 levels deep under %s leaves the page standing', async (_root, open, close) => {
    quiet()
    const deep = `root = ${open.repeat(20_000)}Text("deep")${close.repeat(20_000)}`
    expect(() => draw(deep)).not.toThrow()
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(document.body.textContent).toMatch(/could not be drawn|deep/)
  })

  it('whose names chase each other in a ring leaves the page standing', () => {
    quiet()
    const ring = 'root = Col([a])\na = Col([b])\nb = Col([a])'
    expect(() => draw(ring)).not.toThrow()
  })

  it('draws the 5,000 rows a read returned, and a text of a million letters', async () => {
    const rows = Array.from({ length: 5000 }, (_, index) => ({ symbol: `SYM${index}`, qty: index }))
    answer({ positions: rows, note: 'x'.repeat(1_000_000) })
    const { container } = draw(
      [
        'root = Col([table, note])',
        'pos = Query("positions", {}, {})',
        'table = Table(["Symbol", "Qty"], @Each(pos.positions, "p", [p.symbol, p.qty]))',
        'note = Text(pos.note)',
      ].join('\n')
    )
    await waitFor(() => expect(container.textContent).toContain('SYM0'), { timeout: 20_000 })
    expect(container.textContent?.length).toBeGreaterThan(1_000_000)
    expectInert()
  }, 60_000)
})

/**
 * A few lines that stand for far more: refused by `render_ui` where it can see
 * it, and held by the page (`vite/viewLanguage.ts`), which alone knows what was
 * read and picked. Each would be drawn whole without the limit.
 */
describe('a view that stands for more than one view may draw', () => {
  const SAID = /could not be drawn/
  const long = (letters: number) => `"${'x'.repeat(letters)}"`

  it.each([
    [
      'a text each $variable joins to itself',
      [
        'root = Col([Text($v6)])',
        `$v0 = ${long(1_000)}`,
        ...Array.from({ length: 6 }, (_, at) => `$v${at + 1} = $v${at} + $v${at}`),
      ],
    ],
    [
      'the text of a list that holds itself four times over',
      ['root = Col([Text("" + c)])', `a = ${long(3_000)}`, 'b = [a, a]', 'c = [b, [b, b], b]'],
    ],
    [
      'a loop inside a loop',
      ['root = Col(@Each(@Range(0, 200), "i", Row(@Each(@Range(0, 200), "j", Spacer("sm")))))'],
    ],
    [
      'a part named twice by each part above it',
      [
        'root = Col([p0])',
        ...Array.from({ length: 11 }, (_, at) => `p${at} = Row([p${at + 1}, p${at + 1}])`),
        `p11 = Row([${Array.from({ length: 12 }, () => 'Spacer("sm")').join(', ')}])`,
      ],
    ],
    [
      'hundreds of charts',
      [
        `root = Col([${Array.from({ length: 250 }, () => 'c').join(', ')}])`,
        'c = Chart("line", [{t: "a", v: 1}], "t", ["v"])',
      ],
    ],
  ])(
    'draws none of it and says so: %s',
    async (_what, lines) => {
      vi.spyOn(console, 'error').mockImplementation(() => undefined)
      const { container } = draw(lines.join('\n'))
      expect(await screen.findByText(SAID, {}, { timeout: 10_000 })).toBeInTheDocument()
      expect(container.textContent?.length).toBeLessThan(200)
      expect(container.querySelectorAll('*').length).toBeLessThan(100)
    },
    20_000
  )

  it.each([
    ['Replace', `@Replace(${long(200)}, "x", ${long(200)})`],
    ['Join', `@Join(@Range(0, 200), ${long(200)})`],
    ['Pivot', '@Count(@Pivot(@Each(@Range(0, 800), "i", {k: i, c: i}), "k", "c"))'],
  ])('leaves out what @%s would make too large, and draws the rest', async (_name, made) => {
    const { container } = draw(`root = Col([Text("before"), Text([${made}]), Text("after")])`)
    expect(await screen.findByText(SAID)).toBeInTheDocument()
    expect(container.textContent).toMatch(/^before--after/)
  })

  it('keeps a picked text that would double with each click at its last length', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => undefined)
    draw(
      [
        'root = Col([Button("Again", Action([@Set($t, $t + $t)])), Text($t)])',
        `$t = ${long(3_000)}`,
      ].join('\n')
    )
    const again = await screen.findByRole('button', { name: 'Again' })
    const shown = () => document.body.textContent?.replaceAll(/[^x]/g, '').length
    expect(shown()).toBe(3_000)
    for (let click = 0; click < 5; click += 1) fireEvent.click(again)
    await waitFor(() => expect(shown()).toBe(12_000))
  })
})
