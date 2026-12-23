import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { PortfolioEntry } from '@/api/strategy-portfolio'
import { expectControlsNamed } from '@/test/a11y-utils'
import StrategyPortfolio from './StrategyPortfolio'

/**
 * A saved watchlist that fails to load is not an empty watchlist (TOOLS-11,
 * gate T14). The web turned a failed request into `[]`, so a refresh could
 * replace saved strategies with "No strategies yet".
 */

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  remove: vi.fn(),
}))

vi.mock('@/api/strategy-portfolio', () => ({
  strategyPortfolioApi: { list: mocks.list, remove: mocks.remove },
}))
vi.mock('@/hooks/useMarketData', () => ({
  useMarketData: () => ({
    data: new Map(),
    isConnected: false,
    isPaused: false,
    isFallbackMode: false,
  }),
}))
vi.mock('@/utils/toast', () => ({
  showToast: { error: vi.fn(), success: vi.fn(), warning: vi.fn(), info: vi.fn() },
}))

function entry(id: number, name: string, watchlist: 'mytrades' | 'simulation'): PortfolioEntry {
  return {
    id,
    watchlist,
    name,
    underlying: 'NIFTY',
    exchange: 'NFO',
    expiry: '27-OCT-26',
    legs: [],
    notes: null,
    created_at: null,
    updated_at: null,
  }
}

const IRON = entry(1, 'Iron condor', 'mytrades')
const STRADDLE = entry(2, 'Short straddle', 'simulation')

function renderPage() {
  return render(
    <MemoryRouter>
      <StrategyPortfolio />
    </MemoryRouter>
  )
}

beforeEach(() => {
  mocks.list.mockReset()
  mocks.remove.mockReset()
})

describe('Strategy Portfolio lists', () => {
  it('says a watchlist failed instead of calling it empty, and Retry recovers', async () => {
    mocks.list
      .mockRejectedValueOnce(new Error('Network Error'))
      .mockResolvedValueOnce([STRADDLE])
      .mockResolvedValueOnce([IRON])
      .mockResolvedValueOnce([STRADDLE])
    renderPage()
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Could not load your MyTrades strategies')
    expect(screen.queryByText('No strategies in MyTrades yet.')).toBeNull()
    expect(screen.getByRole('tab', { name: /MyTrades/ })).toHaveTextContent('MyTrades--')
    expect(screen.getByRole('tab', { name: /Simulation/ })).toHaveTextContent('Simulation1')
    fireEvent.click(within(alert).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.getByText('Iron condor')).toBeInTheDocument())
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('keeps the last loaded list, marked as such, when a refresh fails', async () => {
    mocks.list
      .mockResolvedValueOnce([IRON])
      .mockResolvedValueOnce([STRADDLE])
      .mockRejectedValueOnce(new Error('Network Error'))
      .mockResolvedValueOnce([])
    mocks.remove.mockResolvedValue(undefined)
    renderPage()
    await screen.findByText('Iron condor')
    // A delete in Simulation reloads both lists; MyTrades now fails.
    fireEvent.click(screen.getByRole('tab', { name: /Simulation/ }))
    fireEvent.mouseDown(screen.getByRole('tab', { name: /Simulation/ }))
    await waitFor(() => expect(screen.getByText('Short straddle')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    fireEvent.click(await screen.findByRole('button', { name: /^Delete/ }))
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(4))
    fireEvent.mouseDown(screen.getByRole('tab', { name: /MyTrades/ }))
    fireEvent.click(screen.getByRole('tab', { name: /MyTrades/ }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('The list below is from the last successful load')
    expect(screen.getByText('Iron condor')).toBeInTheDocument()
  })

  it('leaves a strategy with an unpriced open leg out of the total and says so', async () => {
    const leg = {
      id: 'l1',
      segment: 'OPTION',
      side: 'BUY',
      lots: 1,
      lotSize: 65,
      expiry: '27OCT99',
      strike: 25000,
      optionType: 'CE',
      price: 100,
      iv: 0,
      active: true,
      symbol: 'NIFTY27OCT9925000CE',
    }
    const open = { ...IRON, legs: [leg] } as unknown as PortfolioEntry
    const closed = {
      ...entry(3, 'Closed call', 'mytrades'),
      legs: [{ ...leg, exitPrice: 110 }],
    } as unknown as PortfolioEntry
    mocks.list.mockResolvedValueOnce([open, closed]).mockResolvedValueOnce([])
    renderPage()
    await screen.findByText('Iron condor')
    expect(screen.getByText('₹650', { exact: false, selector: '.text-2xl' })).toBeInTheDocument()
    expect(
      screen.getByText('1 strategy has an open leg with no price and is not counted.')
    ).toBeInTheDocument()
    const row = screen.getByText('Iron condor').closest('li') as HTMLElement
    expect(within(row).getByText('--')).toBeInTheDocument()
  })

  it('opens a row by a click on it or by its button, which holds no other button', async () => {
    mocks.list.mockResolvedValueOnce([IRON]).mockResolvedValueOnce([])
    const { container } = renderPage()
    const name = await screen.findByText('Iron condor')
    const legs = screen.getByRole('button', { name: 'Legs of Iron condor' })
    expect(legs).toHaveAttribute('aria-expanded', 'false')
    await expectControlsNamed(container)

    fireEvent.click(name)
    expect(legs).toHaveAttribute('aria-expanded', 'true')
    // Enter or Space on the button reaches the page as a click on it.
    fireEvent.click(legs)
    expect(legs).toHaveAttribute('aria-expanded', 'false')
    // Delete asks, and leaves the row as it was.
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    expect(await screen.findByText('Delete strategy?')).toBeInTheDocument()
    expect(legs).toHaveAttribute('aria-expanded', 'false')
  })
})
