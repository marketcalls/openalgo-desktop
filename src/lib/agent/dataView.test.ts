import { describe, expect, it } from 'vitest'
import { columnFormatter, readDataView } from './dataView'

const TABLE = {
  columns: [
    { key: 'symbol', label: 'Symbol', kind: 'text', format: 'number' },
    { key: 'pnl', label: 'P&L', kind: 'number', format: 'money' },
  ],
  rows: [
    ['SBIN', 1250.5],
    ['TCS', -300],
  ],
  dropped: 0,
}

describe('reading a data view frame', () => {
  it('reads a chart and its table', () => {
    const view = readDataView({
      view: 'rank_bars',
      asked: 'auto',
      reason: null,
      chart: {
        labels: ['SBIN', 'TCS'],
        values: [1250.5, -300],
        value_label: 'P&L',
        format: 'money',
      },
      table: TABLE,
      sources: [{ label: 'r1-kqd', tool: 'get_positions', name: 'positions' }],
    })

    expect(view?.view).toBe('rank_bars')
    expect(view?.chart).toMatchObject({ labels: ['SBIN', 'TCS'], values: [1250.5, -300] })
    expect(view?.sources[0].label).toBe('r1-kqd')
  })

  it.each([
    ['a value that is text', { labels: ['A'], values: ['1'] }],
    ['fewer values than labels', { labels: ['A', 'B'], values: [1] }],
    ['a value that is not finite', { labels: ['A'], values: [Number.NaN] }],
    ['no chart', null],
  ])('shows the table for a chart with %s', (_why, chart) => {
    const view = readDataView({ view: 'rank_bars', chart, table: TABLE })

    expect(view?.view).toBe('table')
    expect(view?.chart).toBeNull()
    expect(view?.table.rows).toHaveLength(2)
  })

  it('refuses a frame whose table it cannot read', () => {
    expect(
      readDataView({ view: 'table', table: { columns: [{ key: 'a' }], rows: [[1, 2]] } })
    ).toBeNull()
    expect(readDataView('nothing')).toBeNull()
  })

  it('keeps a meter whose value lies inside its range only', () => {
    const chart = { value: 5, low: 1, high: 10 }
    expect(readDataView({ view: 'meter', chart, table: TABLE })?.view).toBe('meter')
    expect(
      readDataView({ view: 'meter', chart: { ...chart, value: 11 }, table: TABLE })?.view
    ).toBe('table')
  })
})

describe('figures in a column', () => {
  it('groups in lakh and crore with the decimals the column was stored with', () => {
    const format = columnFormatter({ format: 'number' }, [12345678.5, 2.25])

    expect(format(12345678.5)).toBe('1,23,45,678.50')
    expect(format(2.25)).toBe('2.25')
  })

  it('writes money with two decimals and a percentage with its sign', () => {
    expect(columnFormatter({ format: 'money' }, [1250])(1250)).toBe('1,250.00')
    expect(columnFormatter({ format: 'percent' }, [1.5])(1.5)).toBe('1.50%')
  })
})

describe('reading what the chooser sends', () => {
  it('reads the currency, limit, mark, stack, period in progress and notes', () => {
    const view = readDataView({
      view: 'stacked_bars',
      chart: {
        labels: ['2026-11', '2026-12'],
        series: [{ name: 'FII', values: [40, 42] }],
        format: 'percent',
        type: 'area',
        stacked: 'percent',
        forecast_from: '2026-12',
        currency: null,
        notes: ['Dec 2026 to date, so it is drawn dashed.'],
      },
      table: TABLE,
    })

    expect(view?.chart).toMatchObject({ type: 'area', stacked: 'percent', forecastFrom: '2026-12' })
    expect(view?.notes).toEqual(['Dec 2026 to date, so it is drawn dashed.'])
  })

  it('reads a ranking limit and a money currency, and refuses a currency that is no code', () => {
    const chart = { labels: ['A', 'B'], values: [2, 1], format: 'money', limit: 1 }
    const rupees = readDataView({
      view: 'rank_bars',
      chart: { ...chart, currency: 'INR' },
      table: TABLE,
    })
    const words = readDataView({
      view: 'rank_bars',
      chart: { ...chart, currency: 'rupees' },
      table: TABLE,
    })

    expect(rupees?.chart).toMatchObject({ limit: 1, currency: 'INR' })
    expect(words?.chart).toMatchObject({ currency: null })
  })

  it('reads plain bars and small multiples', () => {
    const bars = readDataView({
      view: 'bars',
      chart: { labels: ['A', 'B'], values: [2, 1], format: 'number', value_label: 'PE' },
      table: TABLE,
    })
    const panels = readDataView({
      view: 'small_multiples',
      chart: {
        labels: ['2026-12-01', '2026-12-02'],
        series: [{ name: 'A', values: [1, 2] }],
        format: 'number',
        type: 'line',
      },
      table: TABLE,
    })

    expect(bars?.view).toBe('bars')
    expect(panels?.view).toBe('small_multiples')
  })
})
