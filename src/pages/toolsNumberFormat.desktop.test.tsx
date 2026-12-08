import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import type * as PlotlyTypes from 'plotly.js'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PLOTLY_INDIAN_LOCALE } from '@/lib/trading/format'

/**
 * The parts of the Indian number formats (web openalgo#2658) that the web's
 * toolsNumberFormat.test.tsx, carried over unchanged, leaves unchecked on
 * OI Range, Gamma Density and Strike Profile: the Plotly locale that groups
 * their hovers and axes 3-2-2, the grouped axes and labels themselves, OI
 * Range's totals in lakh and crore, and Strike Profile's strikes as listed.
 * They live here so the web's file still carries over by diff.
 */

interface PlotProps {
  data: PlotlyTypes.Data[]
  layout: Partial<PlotlyTypes.Layout>
  config?: Partial<PlotlyTypes.Config>
}

const mocks = vi.hoisted(() => {
  const listing = () => ({ getUnderlyings: vi.fn(), getExpiries: vi.fn() })
  return {
    plots: [] as PlotProps[],
    gamma: { ...listing(), getGammaDensity: vi.fn() },
    oiTracker: { ...listing(), getOIData: vi.fn(), getMaxPain: vi.fn() },
    strikeProfile: { ...listing(), getProfileData: vi.fn() },
  }
})

vi.mock('@/api/gamma-density', () => ({ gammaDensityApi: mocks.gamma }))
vi.mock('@/api/oi-tracker', () => ({ oiTrackerApi: mocks.oiTracker }))
vi.mock('@/api/strike-profile', () => ({ strikeProfileApi: mocks.strikeProfile }))
vi.mock('@/lib/Plot2D', () => ({
  default: (props: PlotProps) => {
    mocks.plots.push(props)
    return null
  },
}))
vi.mock('@/utils/toast', () => ({
  showToast: { error: vi.fn(), success: vi.fn(), warning: vi.fn(), info: vi.fn() },
}))
vi.mock('@/hooks/useSupportedExchanges', () => {
  const exchanges = [{ value: 'NFO', label: 'NFO' }]
  const value = {
    toolsFnoExchanges: exchanges,
    defaultToolsFnoExchange: 'NFO',
    fnoExchanges: exchanges,
    defaultFnoExchange: 'NFO',
    defaultUnderlyings: { NFO: ['NIFTY'] },
    isCrypto: false,
  }
  return { useSupportedExchanges: () => value }
})

// 10:15 IST on 7 Dec 2026.
const NOW = Date.UTC(2026, 11, 7, 4, 45)

// CE OI sums to 85,000, under a lakh, written out in full; PE OI to
// 99,97,000, which rounds to 100.0 lakh and so reads as a crore.
const OI_RANGE_REPLY = {
  status: 'success',
  underlying: 'NIFTY',
  spot_price: 25752.8,
  futures_price: 25894.3,
  lot_size: 75,
  pcr_oi: 117.6,
  pcr_volume: 1.1,
  total_ce_oi: 85_000,
  total_pe_oi: 9_997_000,
  atm_strike: 25750,
  chain: [
    { strike: 25700, ce_oi: 25_000, pe_oi: 3_000_000 },
    { strike: 25750, ce_oi: 30_000, pe_oi: 3_500_000 },
    { strike: 25800, ce_oi: 30_000, pe_oi: 3_497_000 },
  ],
}

const band = {
  sigma_move: 150,
  one_sigma_low: 25600,
  one_sigma_high: 25900,
  two_sigma_low: 25450,
  two_sigma_high: 26050,
}

const GAMMA_REPLY = {
  status: 'success',
  spot_price: 25752.8,
  atm_strike: 25750,
  atm_iv: 12.5,
  dte_days: 3,
  ...band,
  intraday_band: band,
  expiry_band: band,
  chain: OI_RANGE_REPLY.chain.map((row) => ({
    ...row,
    iv: 12.5,
    density_intraday: 1,
    density_expiry: 2,
  })),
}

const profileCell = {
  ce_oi: 1_234_567,
  pe_oi: 765_432,
  ce_gex: 10,
  pe_gex: -4,
  ce_dex: 3,
  pe_dex: -1,
  gex: 6,
  dex: 2,
  unpriced: false,
}

const profileReply = (underlying: string, spot: number, strikes: number[]) => ({
  status: 'success',
  underlying,
  exchange: 'NFO',
  spot_price: spot,
  as_of: NOW / 1000,
  range_pct: 5,
  strikes,
  flip: null,
  call_wall: strikes[strikes.length - 1],
  put_wall: strikes[0],
  expiries: [
    {
      expiry: '28AUG26',
      expiry_ts: null,
      dte: 3,
      available: true,
      net_gex: 18,
      net_dex: 6,
      cells: strikes.map(() => profileCell),
    },
  ],
})

const lastPlot = (): PlotProps => mocks.plots[mocks.plots.length - 1]

const hoverTemplates = (plot: PlotProps): (string | string[] | undefined)[] =>
  plot.data.map((trace) => ('hovertemplate' in trace ? trace.hovertemplate : undefined))

const annotationTexts = (plot: PlotProps): (string | undefined)[] =>
  (plot.layout.annotations ?? []).map((note) => note.text)

beforeEach(() => {
  mocks.plots.length = 0
  for (const api of [mocks.gamma, mocks.oiTracker, mocks.strikeProfile]) {
    for (const fn of Object.values(api)) fn.mockReset()
    api.getUnderlyings.mockResolvedValue({ status: 'success', underlyings: ['NIFTY'] })
    api.getExpiries.mockResolvedValue({ status: 'success', expiries: ['28-AUG-2026'] })
  }
  mocks.oiTracker.getOIData.mockResolvedValue(OI_RANGE_REPLY)
  mocks.gamma.getGammaDensity.mockResolvedValue(GAMMA_REPLY)
  mocks.strikeProfile.getProfileData.mockResolvedValue(
    profileReply('NIFTY', 25752.8, [25700, 25750, 25800])
  )
  // Only the clock is faked: the pages' own timers and waitFor keep running.
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
})

afterEach(() => {
  vi.useRealTimers()
})

describe('OI Range', () => {
  it('writes a total under a lakh in full and one that rounds to 100 lakh as a crore', async () => {
    const { default: OIRange } = await import('./OIRange')
    render(<OIRange />)
    expect(await screen.findByText('Total CE OI: 85,000')).toBeInTheDocument()
    expect(screen.getByText('Total PE OI: 1.0Cr')).toBeInTheDocument()
  })

  it('has Plotly group the OI axis, its hovers and the strike labels the Indian way', async () => {
    const { default: OIRange } = await import('./OIRange')
    render(<OIRange />)
    await waitFor(() => expect(annotationTexts(lastPlot())).toContain('NIFTY ATM Strike 25,750'))
    const plot = lastPlot()
    expect(plot.config).toMatchObject(PLOTLY_INDIAN_LOCALE)
    expect(plot.layout.yaxis?.tickformat).toBe(',')
    expect(plot.layout.xaxis?.ticktext).toEqual(['25,700', '25,750', '25,800'])
    expect(hoverTemplates(plot)).toEqual([
      'Strike %{text}<br>CE OI: %{y:,}<extra></extra>',
      'Strike %{text}<br>PE OI: %{y:,}<extra></extra>',
    ])
  })
})

describe('Gamma Density', () => {
  it('hands Plotly the Indian grouping for its strike axis', async () => {
    const { default: GammaDensity } = await import('./GammaDensity')
    render(<GammaDensity />)
    await screen.findByText('25,752.80')
    const plot = lastPlot()
    expect(plot.config).toMatchObject(PLOTLY_INDIAN_LOCALE)
    expect(plot.layout.xaxis?.tickformat).toBe(',')
  })
})

describe('Strike Profile', () => {
  it('has Plotly group the strike axis and hover, and marks spot to two decimals', async () => {
    const { default: StrikeProfile } = await import('./StrikeProfile')
    render(<StrikeProfile />)
    await screen.findByText('25,752.80')
    fireEvent.click(screen.getAllByRole('button', { name: 'Chart' })[0])
    await waitFor(() => expect(annotationTexts(lastPlot())).toContain('Spot 25,752.80'))
    const plot = lastPlot()
    expect(plot.config).toMatchObject(PLOTLY_INDIAN_LOCALE)
    expect(plot.layout.yaxis?.tickformat).toBe(',')
    const hovers = hoverTemplates(plot)
    expect(hovers).toHaveLength(1)
    expect(hovers[0]).toMatch(/^Strike %\{y:,\}<br>/)
  })

  it('writes a fractional strike as listed in the rows and the cell tooltips', async () => {
    mocks.strikeProfile.getUnderlyings.mockResolvedValue({
      status: 'success',
      underlyings: ['TATASTEEL'],
    })
    mocks.strikeProfile.getProfileData.mockResolvedValue(
      profileReply('TATASTEEL', 290.35, [287.5, 290, 292.5])
    )
    const { default: StrikeProfile } = await import('./StrikeProfile')
    render(<StrikeProfile />)
    await screen.findByText('290.35')
    const body = within(screen.getAllByRole('table')[0]).getAllByRole('rowgroup')[1]
    const rowHeaders = within(body)
      .getAllByRole('rowheader')
      .map((th) => th.textContent)
    expect(rowHeaders).toEqual(['292.5', '290', '287.5'])

    const firstRow = within(body).getAllByRole('row')[0]
    const tip = within(firstRow).getAllByRole('cell')[0].getAttribute('title') ?? ''
    const lines = tip.split('\n')
    expect(lines[0]).toMatch(/^292\.5 /)
    expect(lines[2]).toMatch(/, OI 12,34,567$/)
    expect(lines[3]).toMatch(/, OI 7,65,432$/)
  })
})
