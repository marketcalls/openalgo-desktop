import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { render, screen, within } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { checkA11y } from '@/test/a11y-utils'
import { DataViewCard } from './DataViewCard'
import { VizBlock } from './VizBlock'

/** What the web drew of each recorded read; the Rust tests hold the server to it. */
const RECORDED: { cases: { drawn: { view: string }; chart: unknown }[] } = JSON.parse(
  readFileSync(
    resolve(
      dirname(fileURLToPath(import.meta.url)),
      '../../../../src-tauri/tests/fixtures/agent/data_views.json'
    ),
    'utf8'
  )
)

const TABLE = {
  columns: [
    { key: 'symbol', label: 'Symbol', kind: 'text', format: 'number' },
    { key: 'pnl', label: 'P&L', kind: 'number', format: 'money', currency: 'INR' },
  ],
  rows: [
    ['SBIN', 1234567.5],
    ['TCS', -300],
  ],
  dropped: 0,
}

const RANKED = {
  view: 'rank_bars',
  shape: 'ranking',
  asked: 'auto',
  reason: null,
  chart: {
    labels: ['SBIN', 'TCS'],
    values: [1234567.5, -300],
    value_label: 'P&L',
    format: 'money',
    notes: ['The 2 lowest by P&L, highest first: the arrow turns them lowest first.'],
  },
  table: TABLE,
  sources: [{ label: 'r1-kqd', tool: 'get_positions', name: 'positions' }],
}

const TABLED = { ...RANKED, view: 'table', chart: null }

describe('a data view', () => {
  it('shows the stored rows of a chart, and says that the chart is not drawn', async () => {
    const { container } = render(
      <DataViewCard spec={RANKED} title="P&L by position" source="Data: r1-kqd" />
    )

    const rows = screen.getByRole('table', { name: 'The rows the tool read' })
    expect(within(rows).getByRole('columnheader', { name: 'P&L (INR)' })).toBeInTheDocument()
    expect(within(rows).getByText('12,34,567.50')).toBeInTheDocument()
    expect(within(rows).getByText('-300.00')).toBeInTheDocument()
    expect(screen.getByText('This version shows the rows, not the chart.')).toBeInTheDocument()
    expect(screen.queryByText(/the arrow turns them/)).toBeNull()
    expect(screen.getAllByText('P&L by position')).toHaveLength(1)
    expect(screen.getByText('Snapshot. Source: Data: r1-kqd')).toBeInTheDocument()
    await checkA11y(container)
  })

  it('shows a table, and why, when the result fits no chart', () => {
    render(<DataViewCard spec={{ ...TABLED, reason: 'it holds no figure to rank' }} />)

    expect(screen.getByText('Shown as a table: it holds no figure to rank')).toBeInTheDocument()
    expect(screen.queryByText(/not the chart/)).toBeNull()
  })

  it('marks a value the read does not have, and never writes it as zero', () => {
    const table = {
      ...TABLE,
      columns: [
        TABLE.columns[0],
        { key: 'oi', label: 'OI', kind: 'number', format: 'count' },
        { key: 'time', label: 'Time', kind: 'time', format: 'number' },
      ],
      rows: [
        ['NIFTY', null, 1_797_485_043],
        ['SBIN', 0, 1_797_485_043_000],
        ['TCS', 1200000, '2026-12-17'],
      ],
    }
    render(<DataViewCard spec={{ ...TABLED, table }} title="Open interest" />)

    const cells = screen.getAllByRole('row').map((row) => row.textContent)
    expect(cells).toEqual([
      'SymbolOITime',
      'NIFTY--17 Dec 2026, 10:54',
      'SBIN017 Dec 2026, 10:54',
      'TCS12,00,0002026-12-17',
    ])
    expect(screen.getByTitle('Not in what the tool read')).toHaveTextContent('--')
  })

  it.each([
    [null, ['The read left 172 rows out.']],
    [
      'the read left 172 rows out, so it is not drawn as a ranking',
      ['Shown as a table: the read left 172 rows out, so it is not drawn as a ranking'],
    ],
    [
      'no column names each row',
      ['The read left 172 rows out.', 'Shown as a table: no column names each row'],
    ],
  ])('says once what a cut read left out, beside the reason %s', (reason, notes) => {
    const table = { ...TABLE, cut: 'the read left 172 rows out' }

    render(<DataViewCard spec={{ ...TABLED, reason, table }} title="History" />)

    for (const note of notes) expect(screen.getByText(note)).toBeInTheDocument()
    expect(screen.getAllByText(/172 rows out/)).toHaveLength(1)
  })

  it('gives each result of its own a table and its notes, named by that result', () => {
    const table = {
      columns: [{ key: 'source', label: 'Source', kind: 'text', format: 'number' }],
      rows: [['wide'], ['funds']],
      dropped: 0,
      hidden: null,
      cut: null,
      parts: [
        {
          ...TABLE,
          name: 'wide',
          hidden: '10 more columns are not shown: W47, W48',
          cut: 'the read left 3 results out',
        },
        { ...TABLE, name: 'funds', dropped: 2 },
      ],
    }

    render(<DataViewCard spec={{ ...TABLED, table }} title="Wide and narrow" />)

    expect(screen.getByRole('table', { name: 'wide' })).toBeInTheDocument()
    expect(screen.getByRole('table', { name: 'funds' })).toBeInTheDocument()
    expect(screen.getByText('wide: 10 more columns are not shown: W47, W48.')).toBeInTheDocument()
    expect(screen.getByText('wide: The read left 3 results out.')).toBeInTheDocument()
    expect(
      screen.getByText('funds: 2 more rows were read than this view holds.')
    ).toBeInTheDocument()
  })

  it('says so when a stored view cannot be read', () => {
    render(<DataViewCard spec={{ view: 'rank_bars' }} title="Moves" />)

    expect(screen.queryByRole('table')).toBeNull()
    expect(screen.getByText(/data view/)).toBeInTheDocument()
  })

  it('is drawn by the answer that holds it', () => {
    render(
      <VizBlock
        item={{ kind: 'data_view', spec: RANKED, title: 'P&L by position', source: '', at: 0 }}
      />
    )

    expect(screen.getByRole('figure', { name: 'P&L by position' })).toBeInTheDocument()
  })
})

describe('the views the server chooses', () => {
  const charted = RECORDED.cases.filter((one) => one.chart !== null)

  it('reads the chart of every one the web recorded', () => {
    const { rerender } = render(<DataViewCard spec={RANKED} />)
    for (const { drawn, chart } of charted) {
      rerender(<DataViewCard spec={{ ...drawn, chart, table: TABLE }} title="View" />)
      const read = screen.queryByText('This version shows the rows, not the chart.')
      expect(read, `${drawn.view}: ${JSON.stringify(chart)}`).not.toBeNull()
    }
    expect(new Set(charted.map((one) => one.drawn.view)).size).toBe(11)
  })
})
