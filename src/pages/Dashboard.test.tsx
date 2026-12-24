/**
 * What this pins about the funds strip.
 *
 * A figure the server did not send is not a zero. Read as 0.00, an absent
 * collateral or margin figure looks like an empty account, so the strip shows
 * the missing dash for it, and a zero the server did send still reads 0.00.
 * Nor is one mode's money ever shown as the other's.
 */

import { act, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: () => {} }))

import { useThemeStore } from '@/stores/themeStore'
import Dashboard from './Dashboard'

// collateral arrives blank and utiliseddebits not at all.
const FUNDS = {
  availablecash: '125000.50',
  collateral: '',
  m2munrealized: '0',
  m2mrealized: '-250.75',
}

const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
  const url = String(input)
  const body = url.includes('/auth/dashboard-data')
    ? { status: 'success', data: FUNDS }
    : { status: 'success', total_symbols: 10 }
  return { ok: true, status: 200, json: async () => body } as Response
})

/** The figure drawn under a funds label. */
function figure(label: string): string | null | undefined {
  return screen.getByText(label, { selector: 'span' }).nextElementSibling?.textContent
}

beforeEach(() => {
  fetchMock.mockClear()
  vi.stubGlobal('fetch', fetchMock)
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('Dashboard funds', () => {
  it('reads -- for a figure the server did not send, never 0.00', async () => {
    render(
      <MemoryRouter>
        <Dashboard />
      </MemoryRouter>
    )

    await waitFor(() => expect(figure('Available Balance')).toBe('1.25L'))
    expect(figure('Collateral')).toBe('--')
    expect(figure('Utilised Margin')).toBe('--')
    expect(figure('Unrealized P&L')).toBe('0.00')
    expect(figure('Realized P&L')).toBe('-250.75')
  })

  it('reads -- for a figure that is not a number, never 0.00', async () => {
    fetchMock.mockImplementationOnce(
      async () =>
        ({
          ok: true,
          status: 200,
          json: async () => ({ status: 'success', data: { ...FUNDS, availablecash: 'N/A' } }),
        }) as Response
    )
    render(
      <MemoryRouter>
        <Dashboard />
      </MemoryRouter>
    )

    await waitFor(() => expect(figure('Realized P&L')).toBe('-250.75'))
    expect(figure('Available Balance')).toBe('--')
  })
})

describe('Dashboard funds after a switch between Live and Analyzer', () => {
  const LABELS = [
    'Available Balance',
    'Collateral',
    'Unrealized P&L',
    'Realized P&L',
    'Utilised Margin',
  ]
  const show = () =>
    render(
      <MemoryRouter>
        <Dashboard />
      </MemoryRouter>
    )
  /** The funds reads in turn; every other request answers as usual. */
  function answerFunds(...replies: Array<() => Promise<unknown>>) {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const reply = String(input).includes('/auth/dashboard-data') ? replies.shift() : undefined
        const body = reply ? await reply() : { status: 'success', total_symbols: 10 }
        return { ok: true, status: 200, json: async () => body } as Response
      })
    )
  }
  const funds = (availablecash: string) => async () => ({
    status: 'success',
    data: { ...FUNDS, availablecash },
  })
  const switchMode = () => act(() => useThemeStore.getState().setAppMode('analyzer'))

  beforeEach(() => useThemeStore.setState({ appMode: 'live' }))

  it("reads -- when the new mode's funds cannot be read", async () => {
    answerFunds(funds('125000.50'), async () => ({
      status: 'error',
      message: 'Sandbox funds could not be read',
    }))
    show()
    await waitFor(() => expect(figure('Available Balance')).toBe('1.25L'))

    switchMode()
    expect(await screen.findByText('Sandbox funds could not be read')).toBeInTheDocument()
    for (const label of LABELS) expect(figure(label)).toBe('--')
  })

  it('drops funds that were on their way when the mode changed', async () => {
    let late: (value: unknown) => void = () => {}
    answerFunds(
      () =>
        new Promise((resolve) => {
          late = resolve
        }),
      funds('10000000')
    )
    show()
    switchMode()
    await waitFor(() => expect(figure('Available Balance')).toBe('1.00Cr'))

    const live = await funds('125000.50')()
    await act(async () => late(live))
    expect(figure('Available Balance')).toBe('1.00Cr')
  })
})
