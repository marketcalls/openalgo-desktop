/**
 * A chat written in 1.0.4 to 1.0.16 opens in 2.0.0 with its cards.
 *
 * `fixtures/stored-cards.json` holds a card of every component and look those
 * versions could store, with `shown`: the text their own renderer
 * (`@openuidev/react-ui` 0.13.10) put on the page for it, recorded before that
 * library left. What was on the page then has to be on the page now.
 */

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { axe, toHaveNoViolations } from 'jest-axe'
import { afterEach, describe, expect, it, vi } from 'vitest'
import cards from '@/lib/agent/fixtures/stored-cards.json'
import { saidIn } from '@/lib/agent/storedCards'
import { StoredCardViz } from './StoredCardViz'
// Loaded with the file: a chart's first draw would otherwise wait for the whole library.
import './DashboardChart'

interface Stored {
  name: string
  markup: string
  shown: string[]
  chart?: boolean
  partial?: boolean
}

expect.extend(toHaveNoViolations)

const STORED = cards as Stored[]
const AS_TEXT = /could not be drawn, so what it says is shown as text/

function shownText(container: HTMLElement): string {
  return (container.textContent ?? '').replace(/\s+/g, ' ')
}

/**
 * What to look for of a text the old renderer showed. It wrote a pie's shares
 * and a list's numbers itself, and a table in markdown as its bars and dashes,
 * which is a table now.
 */
function words(was: string): string[] {
  if (/^\d+\.\d%$|^\d$/.test(was)) return []
  if (was.startsWith('|')) return was.split(/[|\s-]+/).filter(Boolean)
  return [was.replace(/\s+/g, ' ')]
}

async function draw(markup: string) {
  const view = render(<StoredCardViz markup={markup} />)
  await act(async () => {})
  return view
}

afterEach(() => vi.restoreAllMocks())

describe('a card stored by an earlier version', () => {
  it.each(STORED)(
    'shows all it showed then: $name',
    async ({ markup, shown, chart, partial }) => {
      const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined)
      const { container } = await draw(markup)
      if (chart) {
        await waitFor(() =>
          expect(container.querySelector('.openui-dashboard-card')).not.toBeNull()
        )
      }
      const text = shownText(container)
      for (const was of shown.flatMap(words)) expect(text).toContain(was)
      if (chart) for (const said of saidIn(markup)) expect(text).toContain(said)
      if (!partial) expect(text).not.toContain('could not be drawn')
      expect(container.querySelectorAll('img, a[href], iframe, script, form')).toHaveLength(0)
      expect(await axe(container)).toHaveNoViolations()
      expect(logged).not.toHaveBeenCalled()
    },
    30_000
  )

  it('shows a part no version ever had as its words, under a sentence', async () => {
    const card = STORED.find((one) => one.name === 'one part the version never had')
    const { container } = await draw(card?.markup ?? '')
    expect(screen.getByText('Kept')).toBeInTheDocument()
    expect(screen.getByText('Inside the carousel')).toBeInTheDocument()
    expect(shownText(container)).toMatch(AS_TEXT)
  })

  it.each([
    ['no root at all', 'note = TextContent("Left behind")', 'Left behind'],
    [
      'a card with nothing in it that can be drawn',
      'root = Card([Odd("Words in it")])',
      'Words in it',
    ],
    [
      'a root that only stands inside a table',
      'root = Col("Lone column", ["SBIN"])',
      'Lone column',
    ],
    ['text that is not markup', 'just "some words" here', 'some words'],
  ])('shows %s as text, never an empty box', async (_, markup, words) => {
    const { container } = await draw(markup)
    expect(shownText(container)).toMatch(AS_TEXT)
    expect(screen.getByText(words)).toBeInTheDocument()
  })

  it('shows a card that fails while it is drawn as text', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined)
    const deep = `root = Card([${'['.repeat(9000)}${']'.repeat(9000)}, TextContent("Still said")])`
    const { container } = await draw(deep)
    expect(shownText(container)).toContain('Still said')
  })

  it('says a missing figure is missing, and never writes it as zero', async () => {
    const { container } = await draw(
      'root = Card([t])\nt = Table([Col("Strike", [24000, 24100]), Col("OI", [120500, null], "number")])'
    )
    const last = [...container.querySelectorAll('tbody tr')].map((row) => row.lastElementChild)
    expect(last.map((cell) => cell?.textContent)).toEqual(['120500', '--'])
    expect(last[1]?.querySelector('[title]')).toHaveAttribute(
      'title',
      'The card gives no value here'
    )
  })

  it('shows the figures of a chart it cannot draw', async () => {
    const { container } = await draw(
      'root = Card([p])\np = PieChart(["Profit", "Loss"], [60, -40], "pie")'
    )
    expect(shownText(container)).toContain(
      'This chart could not be drawn, so its figures are shown.'
    )
    expect(screen.getByText('-40')).toBeInTheDocument()
  })

  it('runs nothing a card says, and opens no address', async () => {
    const markup = [
      'root = Card([a, b, c, d])',
      'a = TextContent("<script>window.ran = 1</script><img src=x onerror=\\"window.ran = 1\\">")',
      'b = MarkDownRenderer("[press](javascript:window.ran=1) ![p](/x.png) <a href=\\"/x\\">go</a>")',
      'c = Callout("info", "T", "[x](https://example.com)")',
      'd = ListBlock([ListItem("Funds", "Cash", {src: "/x.png", alt: "x"}, "Open", Action([@OpenUrl("javascript:alert(1)")]))], "image")',
    ].join('\n')
    const { container } = await draw(markup)
    expect(container.querySelectorAll('img, a, script, iframe, [onerror], button')).toHaveLength(0)
    expect((window as { ran?: number }).ran).toBeUndefined()
    expect(shownText(container)).toContain('<script>window.ran = 1</script>')
  })

  it('opens a folded section, and says the model typed the figures', async () => {
    const card = STORED.find((one) => one.name === 'folding sections')
    await draw(`${card?.markup}\nlast = TextContent("Rs 1,200.50")`)
    expect(screen.queryByText('The stop was moved.')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'What did not' }))
    expect(screen.getByText('The stop was moved.')).toBeInTheDocument()
    expect(screen.getByText('Numbers typed by the assistant')).toBeInTheDocument()
  })
})
