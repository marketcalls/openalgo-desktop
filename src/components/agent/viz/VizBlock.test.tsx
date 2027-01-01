/**
 * The kind switch, and the one rule that makes it safe to deploy out of step.
 *
 * A backend that learns a fourth kind has to be able to ship before every
 * browser has the client that draws it. The first test is that case: an
 * unrecognised kind renders **nothing at all**, and in particular renders no
 * message about it. An error where an answer should be is worse than a chart
 * that is not there, and the prose the model wrote beside it still stands.
 *
 * The delegation tests deliberately assert only that the branch was taken, not
 * what the renderer drew. Each renderer owns its own spec parsing and its own
 * "nothing to draw" text; asserting that here would be a second copy of their
 * contract, and a copy drifts.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import type { AgentVizItem } from '@/lib/agent/viz'
import { OPENUI_VIZ, openUiSpec } from '@/lib/agent/viz'
import { VizBlock } from './VizBlock'

// The two live cards subscribe through the shared market data manager, which
// opens a WebSocket and fetches a CSRF token. Neither exists in jsdom, and
// neither is what this file is about.
vi.mock('@/lib/MarketDataManager', () => import('@/test/marketDataHarness'))

const client = vi.hoisted(() => ({ post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

// The instrument card mounts the live-quote layer, which reaches the shared
// WebSocket manager and the market calendar. Neither exists in jsdom, and
// neither is what this file is about: it tests that a branch was taken.
vi.mock('@/hooks/useLiveQuote', () => ({
  useLiveQuote: () => ({
    data: {},
    isLive: false,
    isConnected: false,
    isLoading: false,
    isPaused: false,
    isFallbackMode: false,
    dataSource: 'none',
    refresh: async () => {},
  }),
}))

vi.mock('@/hooks/useMarketStatus', () => ({
  useMarketStatus: () => ({
    isMarketOpen: () => false,
    isAnyMarketOpen: () => false,
    isHolidayForExchange: () => false,
    getMarketStatus: () => null,
    timings: [],
    holidays: [],
    isLoading: false,
    error: null,
  }),
}))

function item(kind: string, spec: Record<string, unknown> = {}): AgentVizItem {
  return { kind, spec, title: 'A chart', source: 'history_service', at: 0 }
}

describe('VizBlock', () => {
  beforeAll(async () => {
    // The OpenUI branch is a lazy import, and resolving it for the first time
    // pulls in the whole component library. Warming the module cache here
    // keeps that cost out of a per-test timeout.
    await Promise.all([import('./StoredCardViz'), import('./OpenUiViz')])
  }, 120_000)

  it('renders nothing, and says nothing, for a kind it does not know', () => {
    for (const kind of ['sankey', '', 'CANDLES', 'openui ', 'live', 'live_quote', 'SNAPSHOT']) {
      const { container } = render(<VizBlock item={item(kind, { anything: true })} />)
      expect(container).toBeEmptyDOMElement()
    }
  })

  it('draws OpenUI markup through the OpenUI renderer', async () => {
    render(
      <VizBlock
        item={{
          ...item(OPENUI_VIZ),
          spec: openUiSpec('root = Card([t])\nt = TextContent("Funds available")'),
        }}
      />
    )
    // Awaited, not immediate: the OpenUI runtime is the heaviest of the three
    // and is fetched only once a turn actually composes markup, so the block
    // arrives on the chunk rather than with the page.
    expect(await screen.findByText('Funds available')).toBeInTheDocument()
  })

  it('draws a view by its id, with the values picked in it (desktop)', async () => {
    const program = [
      '$tf = "D"',
      'root = Col([pick, said])',
      'pick = SegmentedControl($tf, [{value: "D", label: "Day"}, {value: "5m", label: "5 minutes"}])',
      'said = Text("Candles of " + $tf)',
    ].join('\n')
    render(
      <VizBlock
        item={{ ...item(OPENUI_VIZ), spec: openUiSpec(program, '0123456789ab', { $tf: '5m' }) }}
        conversationId={9}
      />
    )
    expect(await screen.findByText('Candles of 5m')).toBeInTheDocument()
  })

  it('draws a snapshot, whose trend line reads in the chat the block is in', async () => {
    client.post.mockResolvedValue({
      data: {
        status: 'success',
        data: {
          candles: [
            { timestamp: '2026-10-09T09:15:00+05:30', close: 1510 },
            { timestamp: '2026-10-09T09:20:00+05:30', close: 1512 },
          ],
          reference_close: 1499.5,
        },
      },
    })
    const spec = {
      read: 'multi_quotes',
      data: {
        results: [{ symbol: 'INFY', exchange: 'NSE', data: { ltp: 1512, prev_close: 1499.5 } }],
      },
      as_of: 1791520200,
      mode: 'live',
    }
    render(
      <QueryClientProvider client={new QueryClient()}>
        <VizBlock item={item('snapshot', spec)} conversationId={42} />
      </QueryClientProvider>
    )

    expect(
      await screen.findByRole('img', { name: 'INFY today: 2 five minute closes' })
    ).toBeInTheDocument()
    expect(client.post).toHaveBeenCalledWith(
      '/agent/api/view-data',
      expect.objectContaining({ conversation_id: 42, tool: 'history' })
    )
  })

  it('hands a candles frame to the candle renderer', () => {
    const { container } = render(
      <VizBlock
        item={item('candles', {
          symbol: 'INFY',
          exchange: 'NSE',
          interval: 'D',
          chart_type: 'candlestick',
          bars: [{ time: 1780444800, open: 1, high: 2, low: 1, close: 2 }],
          indicators: [],
        })}
      />
    )
    expect(container).not.toBeEmptyDOMElement()
  })

  it('hands an instrument frame to the instrument card', () => {
    render(
      <VizBlock
        item={item('instrument', {
          symbol: 'RELIANCE',
          exchange: 'NSE',
          currency: 'INR',
          quote: { ltp: 1302.5, prev_close: 1313.1 },
        })}
      />
    )
    expect(screen.getByText('RELIANCE')).toBeInTheDocument()
  })

  it('hands a live quotes frame to the live quotes card', () => {
    render(
      <VizBlock
        item={item('live_quotes', {
          mode: 'LTP',
          instruments: [
            {
              symbol: 'RELIANCE',
              exchange: 'NSE',
              calendar_exchange: 'NSE',
              seed: { ltp: 1302.5 },
            },
          ],
          subscribe: [{ symbol: 'RELIANCE', exchange: 'NSE' }],
          market: { known: false, exchanges: [] },
        })}
      />
    )
    expect(screen.getByText('RELIANCE')).toBeInTheDocument()
  })

  it('hands a live combo frame to the live combo card', () => {
    render(
      <VizBlock
        item={item('live_combo', {
          structure: 'straddle',
          label: 'NIFTY 08SEP26 23850 straddle',
          legs: [
            {
              symbol: 'NIFTY08SEP2623850CE',
              exchange: 'NFO',
              multiplier: 1,
              side: 'BUY',
              seed: { ltp: 120.5 },
            },
          ],
          formula: { kind: 'signed_sum', constant: null, per: 'unit', expression: '' },
          subscribe: [{ symbol: 'NIFTY08SEP2623850CE', exchange: 'NFO' }],
          market: { known: false, exchanges: [] },
        })}
      />
    )
    expect(screen.getByText('NIFTY 08SEP26 23850 straddle')).toBeInTheDocument()
  })

  it('hands a plotly frame to the plotly renderer', () => {
    const { container } = render(
      <VizBlock
        item={item('plotly', {
          engine: '2d',
          data: [{ type: 'bar', x: [1, 2], y: [3, 4] }],
          layout: {},
          config: {},
        })}
      />
    )
    expect(container).not.toBeEmptyDOMElement()
  })

  it('hands a switch that is off to its card', () => {
    const spec = {
      ability: 'The Flow skill',
      name: 'Flow',
      where: "Desk's Skills settings",
      path: '/agent?bot=7&settings=skills',
    }
    render(<VizBlock item={item('setting_off', spec)} />, { wrapper: MemoryRouter })
    expect(screen.getByTestId('setting-off-card')).toBeInTheDocument()
  })

  it('hands a payoff frame to the payoff card (desktop: the web has no test here)', () => {
    render(
      <VizBlock
        item={item('payoff', {
          underlying: 'NIFTY',
          spot: 23873.45,
          legs: [
            {
              id: 'agent-1',
              segment: 'OPTION',
              side: 'SELL',
              lots: 1,
              lotSize: 75,
              expiry: '08SEP26',
              strike: 23850,
              optionType: 'CE',
              price: 120.5,
              iv: 12.5,
              active: true,
              symbol: 'NIFTY08SEP2623850CE',
            },
          ],
        })}
      />
    )
    expect(screen.getByText('NIFTY08SEP2623850CE')).toBeInTheDocument()
  })
})
