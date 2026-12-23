import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PHONE_QUERY } from '@/lib/breakpoints'
import { captureCsv, EARLY_IN_INDIA } from '@/test/csvDownload'
import Search from './Search'

vi.mock('@/utils/toast', () => ({ showToast: { error: vi.fn(), success: vi.fn() } }))

const RESULTS = [
  {
    symbol: 'RELIANCE',
    brsymbol: 'RELIANCE-EQ',
    name: 'RELIANCE INDUSTRIES',
    exchange: 'NSE',
    brexchange: 'NSE',
    token: '2885',
    lotsize: 1,
    freeze_qty: null,
  },
  {
    symbol: 'INFY',
    brsymbol: 'INFY-EQ',
    name: 'INFOSYS',
    exchange: 'NSE',
    brexchange: 'NSE',
    token: '1594',
    lotsize: 1,
    freeze_qty: null,
  },
]

const desktopMatchMedia = window.matchMedia

function matchPhone(phone: boolean) {
  window.matchMedia = vi.fn().mockImplementation((query: string) => ({
    matches: phone && query === PHONE_QUERY,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  }))
}

async function renderResults() {
  render(
    <MemoryRouter initialEntries={['/search?symbol=NSE']}>
      <Search />
    </MemoryRouter>
  )
  await screen.findAllByRole('checkbox', { name: 'Select RELIANCE' })
}

beforeEach(() => {
  vi.stubGlobal(
    'fetch',
    vi.fn(
      async () =>
        ({ ok: true, json: async () => ({ results: RESULTS, total: RESULTS.length }) }) as Response
    )
  )
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  window.matchMedia = desktopMatchMedia
})

describe('Search results', () => {
  it('draws each result once, in the table, from 768', async () => {
    matchPhone(false)
    await renderResults()

    expect(screen.getByRole('table')).toBeInTheDocument()
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
    expect(screen.getAllByRole('checkbox', { name: 'Select RELIANCE' })).toHaveLength(1)
    expect(screen.getAllByRole('checkbox', { name: 'Select INFY' })).toHaveLength(1)
  })

  it('draws each result once, as a row, on a phone', async () => {
    matchPhone(true)
    await renderResults()

    expect(screen.queryByRole('table')).not.toBeInTheDocument()
    expect(screen.getAllByRole('listitem')).toHaveLength(RESULTS.length)
    expect(screen.getAllByRole('checkbox', { name: 'Select RELIANCE' })).toHaveLength(1)
    expect(screen.getAllByRole('checkbox', { name: 'Select INFY' })).toHaveLength(1)
  })
})

describe('the CSV of the results', () => {
  it('is named by the day in India', async () => {
    await renderResults()
    vi.spyOn(Date, 'now').mockReturnValue(EARLY_IN_INDIA)
    const files = captureCsv()
    await userEvent.click(screen.getByRole('button', { name: 'Download CSV' }))
    expect(files.names).toEqual(['openalgo-search_2026-12-23.csv'])
    expect(files.texts[0]).toContain('INFY,INFY-EQ,INFOSYS,NSE,NSE,1594,1,,')
  })
})
