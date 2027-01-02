/**
 * Desktop: a figure a read does not have stays missing in everything a view
 * works out of it (`vite/viewLanguage.ts`).
 *
 * The expected figures are worked by hand from the rows below.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { ViewHostContext } from '@/lib/agent/viewScope'
import { OpenUiViz } from './OpenUiViz'

const client = vi.hoisted(() => ({ post: vi.fn(), put: vi.fn() }))

vi.mock('@/api/client', () => ({ webClient: client }))
vi.mock('@/lib/MarketDataManager', () => import('@/test/marketDataHarness'))

/** Three strikes; the broker sent no put open interest for the second. */
const CHAIN = [
  { strike: 26000, call: 100, put: 300 },
  { strike: 26050, call: 250, put: null },
  { strike: 26100, call: 150, put: 90 },
]

beforeEach(() => {
  client.post.mockReset()
})

/** What each expression shows, by its own name, once the chain is read. */
async function shown(expressions: Record<string, string>, read: () => unknown) {
  client.post.mockImplementation(async () => {
    const data = read()
    if (data instanceof Error) throw data
    return { data: { status: 'success', data, source: 'Chain', as_of: 1, cached: false } }
  })
  const names = Object.keys(expressions)
  const markup = [
    `root = Col([${names.join(', ')}, done])`,
    'q = Query("oi_by_strike", {underlying: "NIFTY", exchange: "NSE_INDEX", expiry_date: "07JAN27"}, {rows: []})',
    ...names.map((name) => `${name} = Text(["${name}=", ${expressions[name]}, ";"])`),
    'done = Text(["rows=", q.rows.length, ";"])',
  ].join('\n')
  const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const { container } = render(
    <QueryClientProvider client={queries}>
      <ViewHostContext.Provider value={{ conversationId: 7 }}>
        <OpenUiViz markup={markup} view="0123456789ab" />
      </ViewHostContext.Provider>
    </QueryClientProvider>
  )
  return {
    container,
    of: (name: string) =>
      container.textContent?.match(new RegExp(`${name}=([^;]*);`))?.[1].trim() ?? 'not drawn',
  }
}

describe('a view over a column with a gap', () => {
  it('shows no total, average, smallest or largest of it, and those of the whole column', async () => {
    const view = await shown(
      {
        callSum: '@Sum(q.rows.call)',
        putSum: '@Sum(q.rows.put)',
        putSumText: '@Format(@Sum(q.rows.put), "number", 2)',
        callAvg: '@Round(@Avg(q.rows.call), 2)',
        putAvg: '@Avg(q.rows.put)',
        putMin: '@Min(q.rows.put)',
        putMax: '@Max(q.rows.put)',
        callMax: '@Max(q.rows.call)',
      },
      () => ({ rows: CHAIN })
    )
    await waitFor(() => expect(view.of('rows')).toBe('3'))
    expect(view.of('callSum')).toBe('500')
    expect(view.of('callAvg')).toBe('166.67')
    expect(view.of('callMax')).toBe('250')
    for (const name of ['putSum', 'putSumText', 'putAvg', 'putMin', 'putMax']) {
      expect(view.of(name), name).toBe('--')
    }
  })

  it('works nothing out of a missing figure, and divides by no zero', async () => {
    const view = await shown(
      {
        ratio: '@Round(q.rows[0].put / q.rows[0].call, 2)',
        gapRatio: 'q.rows[1].put / q.rows[1].call',
        gapChange: 'q.rows[1].call - q.rows[1].put',
        gapRound: '@Round(q.rows[1].put, 2)',
        gapLess: '-q.rows[1].put',
        byZero: 'q.rows[0].call / 0',
        aside: 'q.rows[1].put >= 0 ? "zero or more" : "not known to be"',
        row: 'q.rows["NIFTY"].call',
      },
      () => ({ rows: CHAIN })
    )
    await waitFor(() => expect(view.of('ratio')).toBe('3'))
    for (const name of ['gapRatio', 'gapChange', 'gapRound', 'gapLess', 'byZero', 'row']) {
      expect(view.of(name), name).toBe('--')
    }
    expect(view.of('aside')).toBe('not known to be')
  })

  it('adds a group up only when the whole group is known, and stops a running total at the gap', async () => {
    const view = await shown(
      {
        groups: '@Join(@GroupBy(q.rows, "side", "put").value, "/")',
        running: '@Count(@Filter(@Cumulative(q.rows, "put").put, "", ">=", 0))',
      },
      () => ({ rows: CHAIN.map((row, index) => ({ ...row, side: index < 2 ? 'low' : 'high' })) })
    )
    await waitFor(() => expect(view.of('rows')).toBe('3'))
    // The low group has the gap; the high one is the 90 alone.
    expect(view.of('groups')).toBe('90')
    // 300, then unknown from the gap on.
    expect(view.of('running')).toBe('1')
  })

  it('shows no total of a read that failed', async () => {
    const view = await shown(
      { total: '@Format(@Sum(q.rows.call), "number", 2)' },
      () => new Error('The broker did not answer.')
    )
    expect(await screen.findByText(/could not be reached for this read/)).toBeInTheDocument()
    expect(view.of('total')).toBe('--')
  })

  it('still adds up a list that is empty, which is known', async () => {
    const view = await shown({ total: '@Sum(q.rows.call)' }, () => ({ rows: [] }))
    await waitFor(() => expect(client.post).toHaveBeenCalled())
    await waitFor(() => expect(view.of('total')).toBe('0'))
  })
})

/** A board of cards over a column whose second strike has no put open interest. */
describe('a dashboard over a column with a gap', () => {
  beforeAll(async () => {
    await import('./dashboardView')
  }, 120_000)

  const inCard = (part: string) => [
    'root = Dashboard([Section("Open interest", [Row([card])])])',
    `card = Card("Put open interest", [${part}], "full")`,
  ]

  async function board(part: string, place: (part: string) => string[] = inCard) {
    client.post.mockResolvedValue({
      data: { status: 'success', data: { rows: CHAIN }, source: 'Chain', as_of: 1, cached: false },
    })
    const markup = [
      ...place(part),
      'q = Query("oi_by_strike", {underlying: "NIFTY", exchange: "NSE_INDEX", expiry_date: "07JAN27"}, {rows: []})',
      'names = @Each(q.rows, "row", "S" + row.strike)',
    ].join('\n')
    const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const { container } = render(
      <QueryClientProvider client={queries}>
        <ViewHostContext.Provider value={{ conversationId: 7 }}>
          <OpenUiViz markup={markup} view="0123456789ab" />
        </ViewHostContext.Provider>
      </QueryClientProvider>
    )
    await waitFor(() => expect(container.textContent).toContain('S26050'), { timeout: 10_000 })
    return container
  }

  it('leaves the total and the average of the column open, and adds up the whole one', async () => {
    const container = await board(
      'Table([Column("Strike", names), Column("Call", q.rows.call, "number", "number", null, null, "sum"), Column("Put", q.rows.put, "number", "number", null, null, "sum"), Column("Put average", q.rows.put, "number", "number", null, null, "average")], 10, true)'
    )
    const totals = [...container.querySelectorAll('tfoot td')].map((cell) => cell.textContent)
    expect(totals).toEqual(['Total', '500', '\u2014', '\u2014'])
  }, 20_000)

  it.each([
    'Donut(names, q.rows.put)',
    'SegmentedBar(names, q.rows.put)',
    'Treemap(names, q.rows.put)',
  ])(
    'says the shares and the total leave it out: %s',
    async (card) => {
      const container = await board(card)
      expect(container.textContent).toContain(
        '1 part has no value, so the shares and the total leave it out: S26050'
      )
      expect(container.textContent).not.toContain('zero or below')
    },
    20_000
  )

  it.each(['Waterfall(names, q.rows.put)', 'Funnel(names, q.rows.put)'])(
    'draws no running total over it: %s',
    async (card) => {
      const container = await board(card)
      expect(container.textContent).toContain(
        'Not drawn: each step adds to the one before it, and one has no value: S26050'
      )
      expect(container.textContent).not.toContain('390')
      expect(container.textContent).not.toContain('+0')
    },
    20_000
  )

  it('names the part of a headline that has no value', async () => {
    const container = await board(
      'Kpi("Put open interest", 390, "number", null, null, null, Split(names, q.rows.put))',
      (part) => ['root = Dashboard([Section("", [Kpis([tile])])])', `tile = ${part}`]
    )
    expect(container.textContent).toContain(
      '1 part has no value, so the shares and the total leave it out: S26050'
    )
  }, 20_000)
})
