import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { AxiosError, type AxiosResponse } from 'axios'
import type { ReactNode } from 'react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BACKTEST_SPEC } from '@/test/backtestFixtures'
import AgentBacktest from './AgentBacktest'

const read = vi.fn()
vi.mock('@/api/agentBacktests', () => ({ readBacktestRun: (run: string) => read(run) }))
vi.mock('@/components/layout/AppChrome', () => ({
  AppChrome: ({ children }: { children: ReactNode }) => <main>{children}</main>,
}))

const RUN = BACKTEST_SPEC.run_id

/** What the app keeps of a run (`agent/backtest/report.rs`, `Run::page`). */
const KEPT = {
  ...BACKTEST_SPEC,
  metrics: { ...BACKTEST_SPEC.metrics, expectancy: 39240.5, sortino: null, turnover: 9876543 },
  charges: { brokerage: '0', stt: '12000.00', gst: '310.40', total_charges: '18234.40' },
  monthly: [
    [2024, 12, 1.5],
    [2025, 1, -2.25],
  ],
  trades: [
    {
      entry_time: '2025-01-06 00:00',
      exit_time: '2025-02-03 00:00',
      side: 'long',
      quantity: 100,
      entry_price: 800,
      exit_price: 820,
      charges: 320.5,
      net_pnl: 1679.5,
      return_pct: 2.1,
      exit_reason: 'Target',
    },
    {
      entry_time: '2025-12-01 00:00',
      exit_time: null,
      side: 'long',
      quantity: 100,
      entry_price: 820,
      exit_price: null,
      charges: 90,
      net_pnl: -90,
      return_pct: -0.11,
      exit_reason: 'still open',
    },
  ],
  trades_in_all: 620,
  inputs: [
    { name: 'Size', value: 100 },
    { name: 'Long only', value: true },
  ],
  data: { source: 'Historify', bars: 1250, first: '2018-10-24', last: '2025-12-31' },
}

function failed(status: number): AxiosError {
  const response = { status, data: {} } as AxiosResponse
  return new AxiosError('no', undefined, undefined, undefined, response)
}

function open() {
  const client = new QueryClient()
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[`/agent/backtests/${RUN}`]}>
        <Routes>
          <Route path="/agent/backtests/:run" element={<AgentBacktest />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

beforeEach(() => {
  read.mockReset()
})

describe('AgentBacktest', () => {
  it('shows the run in full, from what the app kept of it', async () => {
    read.mockResolvedValue(KEPT)
    open()

    expect(
      await screen.findByRole('heading', { level: 1, name: 'Backtest: SupertrendLong' })
    ).toBeInTheDocument()
    expect(read).toHaveBeenCalledWith(RUN)
    expect(screen.getByText(/NSE:SBIN, D, 2021-01-01 to 2025-12-31/)).toBeInTheDocument()
    for (const [label, value] of [
      ['Turnover', 'Rs 98,76,543'],
      ['Expectancy', 'Rs 39,241'],
      ['Sortino', '-'],
      ['All charges', 'Rs 18,234'],
      ['Long only', 'true'],
    ]) {
      expect(screen.getByText(label).nextElementSibling).toHaveTextContent(value)
    }
    expect(screen.getByText(/1250 bars read from Historify, 2018-10-24/)).toHaveTextContent(
      'Past results do not guarantee future returns.'
    )
    expect(screen.getByText(/trend = supertrend/)).toBeInTheDocument()
  })

  it('lists the newest trades first and says how many more there are', async () => {
    read.mockResolvedValue(KEPT)
    open()

    expect(await screen.findByText('Trades, the newest 2 of 620')).toBeInTheDocument()
    const rows = within(screen.getByRole('table', { name: 'Trades, newest first' })).getAllByRole(
      'row'
    )
    expect(rows[1]).toHaveTextContent('2025-12-01 00:00Open')
    expect(rows[2]).toHaveTextContent('Rs 1,680')
    expect(rows[2]).toHaveTextContent('Target')
    expect(screen.getByRole('link', { name: 'Trades CSV' })).toHaveAttribute(
      'href',
      `/agent/api/backtests/${RUN}/trades`
    )
  })

  it('puts each month in its place', async () => {
    read.mockResolvedValue(KEPT)
    open()

    const months = await screen.findByRole('table', { name: 'Return of each month in percent' })
    const cells = (year: string) =>
      within(within(months).getByRole('row', { name: new RegExp(`^${year}`) }))
        .getAllByRole('cell')
        .map((cell) => cell.textContent)
    expect(cells('2024')[12]).toBe('1.50')
    expect(cells('2025').slice(0, 3)).toEqual(['2025', '-2.25', ''])
  })

  it('says that a run is not there, and offers no second try', async () => {
    read.mockRejectedValue(failed(404))
    open()

    expect(await screen.findByText('This backtest is not here')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Trades CSV' })).not.toBeInTheDocument()
  })

  it('tries again when the app did not answer', async () => {
    read.mockRejectedValueOnce(failed(500)).mockResolvedValue(KEPT)
    open()

    await userEvent.click(await screen.findByRole('button', { name: 'Try again' }))

    expect(await screen.findByText('Backtest: SupertrendLong')).toBeInTheDocument()
  })
})
