import { act } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BacktestOnChartContext } from '@/lib/agent/backtestOnChart'
import { type ChartMarker, chartMarkersFrom } from '@/lib/trading/backtestMarkers'
import { CANDLE_PAIRS } from '@/lib/trading/chartTheme'
import { useThemeStore } from '@/stores/themeStore'
import { BACKTEST_SPEC } from '@/test/backtestFixtures'
import { render, screen, userEvent } from '@/test/test-utils'
import { BacktestCard } from './BacktestCard'
import { VizBlock } from './VizBlock'

function rgb(hex: string): string {
  const value = Number.parseInt(hex.slice(1), 16)
  return `rgb(${(value >> 16) & 255}, ${(value >> 8) & 255}, ${value & 255})`
}

beforeEach(() => {
  act(() => useThemeStore.setState({ mode: 'light', appMode: 'live' }))
})

describe('BacktestCard', () => {
  it('shows the header, every figure of the strip, and the run in rupees the Indian way', () => {
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    expect(screen.getByText('Backtest: SupertrendLong')).toBeInTheDocument()
    expect(screen.getByText(/NSE:SBIN/)).toHaveTextContent('2021-01-01 to 2025-12-31')
    expect(screen.getByText(/Capital Rs 10,00,000, 95% of equity per trade/)).toBeInTheDocument()
    for (const [label, value] of [
      ['Net profit', 'Rs 6,67,089'],
      ['Before charges', 'Rs 6,85,323'],
      ['Return', '+66.71%'],
      ['CAGR', '+10.77%'],
      ['Max drawdown', '-27.30%'],
      ['Trades', '17 (+1 open)'],
      ['Win rate', '47.06%'],
      ['Profit factor', '2.31'],
      ['Sharpe', '0.82'],
      ['Exposure', '61.40%'],
      ['Charges', 'Rs 18,234'],
    ]) {
      expect(screen.getByText(label).nextElementSibling).toHaveTextContent(value)
    }
    expect(
      screen.getByText('Max drawdown').nextElementSibling?.nextElementSibling
    ).toHaveTextContent('Rs -4,12,345')
  })

  it('draws the equity against the benchmark, the drawdown and the best and worst trades', () => {
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    expect(screen.getByText(/NIFTY \+48.20%/)).toBeInTheDocument()
    expect(
      screen.getByRole('img', { name: /Equity of SupertrendLong from Rs 10,00,000/ })
    ).toBeInTheDocument()
    expect(screen.getByRole('img', { name: 'Deepest drawdown -27.30%' })).toBeInTheDocument()
    expect(screen.getByText('2023-06-01 to 2023-09-12')).toBeInTheDocument()
    expect(screen.getByText('Rs 1,42,301 (+14.20%)')).toBeInTheDocument()
    expect(screen.getByText('Rs -61,200 (-6.10%)')).toBeInTheDocument()
  })

  it.each([
    ['light', 'live', CANDLE_PAIRS.light],
    ['dark', 'live', CANDLE_PAIRS.dark],
    ['light', 'analyzer', CANDLE_PAIRS.dark],
  ] as const)(
    'colours each year by its sign with the chart theme in %s %s mode',
    (mode, appMode, pair) => {
      act(() => useThemeStore.setState({ mode, appMode }))
      render(<BacktestCard spec={BACKTEST_SPEC} />)

      expect(screen.getByTestId('year-bar-2021').style.backgroundColor).toBe(rgb(pair.up))
      expect(screen.getByTestId('year-bar-2022').style.backgroundColor).toBe(rgb(pair.down))
      expect(screen.getByTestId('year-bar-2022').style.right).toBe('50%')
      expect(screen.getByText('-12.00%').style.color).toBe(rgb(pair.down))
    }
  )

  it('opens the tearsheet in a new tab, downloads the trades, and shows the code on request', async () => {
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    const tearsheet = screen.getByRole('link', { name: 'Tearsheet' })
    expect(tearsheet).toHaveAttribute('href', BACKTEST_SPEC.tearsheet_url)
    expect(tearsheet).toHaveAttribute('target', '_blank')
    expect(tearsheet).toHaveAttribute('rel', 'noopener noreferrer')
    expect(screen.getByRole('link', { name: 'Trades CSV' })).toHaveAttribute('download')
    expect(screen.queryByText(/version 1/)).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'View code' }))

    expect(screen.getByText(/trend = supertrend\(3, 10\)/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Hide code' })).toHaveAttribute(
      'aria-expanded',
      'true'
    )
  })

  it("links nowhere but this server's own backtest routes", () => {
    render(
      <BacktestCard
        spec={{
          ...BACKTEST_SPEC,
          tearsheet_url: 'https://evil.example/tearsheet',
          trades_url: '/agent/api/backtests/../../admin/trades',
        }}
      />
    )

    expect(screen.queryByRole('link', { name: 'Tearsheet' })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Trades CSV' })).not.toBeInTheDocument()
  })

  /** Desktop: the chart's own panel takes no charges, so the card names both results. */
  it('says whose charges it paid and what to know before trusting it', () => {
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    expect(screen.getByText(/Charges are/)).toHaveTextContent(
      "Charges are OpenAlgo's rate card, rates of 2025-12-31: Equity delivery, brokerage Rs 0. Before charges is what the chart's Backtest panel shows."
    )
    expect(screen.getByRole('list', { name: 'What to know about this result' })).toHaveTextContent(
      '1 trade was still open at the end.'
    )
  })

  it('names no rate card for a run that paid no charges', () => {
    render(<BacktestCard spec={{ ...BACKTEST_SPEC, rate_card: null, warnings: [] }} />)

    expect(screen.queryByText(/Charges are/)).not.toBeInTheDocument()
    expect(screen.queryByRole('list', { name: /What to know/ })).not.toBeInTheDocument()
  })

  it('opens the tearsheet in place in the app window, which has no tabs', () => {
    vi.stubGlobal('isTauri', true)
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    expect(screen.getByRole('link', { name: 'Tearsheet' })).not.toHaveAttribute('target')
    vi.unstubAllGlobals()
  })

  /** A daily bar begins at midnight in India, which is the day before in UTC. */
  it('names the days of the curve as they are in India', () => {
    const midnight = Date.parse('2026-01-05T00:00:00+05:30') / 1000
    const curve = [midnight, midnight + 86_400].map((time) => ({
      time,
      equity: 1,
      drawdown_pct: 0,
    }))
    render(<BacktestCard spec={{ ...BACKTEST_SPEC, curve }} />)

    expect(screen.getByText('2026-01-05')).toBeInTheDocument()
    expect(screen.getByText('2026-01-06')).toBeInTheDocument()
  })

  it('draws nothing from a spec without a strategy', () => {
    const { container } = render(<BacktestCard spec={{ symbol: 'SBIN' }} />)

    expect(container).toBeEmptyDOMElement()
  })

  it('is drawn by VizBlock for the backtest kind', () => {
    render(
      <VizBlock
        item={{ kind: 'backtest', spec: BACKTEST_SPEC, title: 'Backtest', source: '', at: 0 }}
      />
    )

    expect(screen.getByText('Backtest: SupertrendLong')).toBeInTheDocument()
  })

  it('offers no chart button off the trading panel', () => {
    render(<BacktestCard spec={BACKTEST_SPEC} />)

    expect(screen.queryByRole('button', { name: 'Show trades on chart' })).not.toBeInTheDocument()
  })

  it('puts the trades on the chart, as the chart backtest marks them, when the chart shows that symbol', async () => {
    const mark = vi.fn(() => true)
    render(
      <BacktestOnChartContext.Provider
        value={{ chart: () => ({ symbol: 'sbin', exchange: 'NSE', interval: 'D' }), mark }}
      >
        <BacktestCard spec={BACKTEST_SPEC} />
      </BacktestOnChartContext.Provider>
    )

    await userEvent.click(screen.getByRole('button', { name: 'Show trades on chart' }))

    const [[marks]] = mark.mock.calls as unknown as [[ChartMarker[]]]
    expect(marks).toEqual(chartMarkersFrom(BACKTEST_SPEC.markers))
    expect(marks.map((each) => [each.time, each.price])).toEqual([
      [1685577600, 560.1],
      [1694476800, 640.5],
    ])
  })

  it('offers no chart button when the chart shows another symbol', () => {
    render(
      <BacktestOnChartContext.Provider
        value={{ chart: () => ({ symbol: 'INFY', exchange: 'NSE', interval: 'D' }), mark: vi.fn() }}
      >
        <BacktestCard spec={BACKTEST_SPEC} />
      </BacktestOnChartContext.Provider>
    )

    expect(screen.queryByRole('button', { name: 'Show trades on chart' })).not.toBeInTheDocument()
  })
})
