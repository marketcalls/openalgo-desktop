import { Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { axe } from '@/test/a11y-utils'
import { render, screen } from '@/test/test-utils'
import ConfigureChartinkSymbols from './chartink/ConfigureChartinkSymbols'
import GoCharting from './GoCharting'
import TradingView from './TradingView'
import TelegramConfig from './telegram/TelegramConfig'

/**
 * Every field on the pages that set up alerts and webhooks says what it is
 * to a screen reader. Their labels stood beside the fields without naming
 * them, on OpenAlgo web as well (docs/web-sync).
 */

vi.mock('@/api/client', () => ({
  webClient: {
    get: vi.fn(async () => ({
      data: {
        status: 'success',
        data: { has_token: true, broadcast_enabled: true, rate_limit_per_minute: 10 },
      },
    })),
    post: vi.fn(),
  },
}))

vi.mock('@/api/chartink', () => ({
  chartinkApi: {
    getStrategy: vi.fn(async () => ({
      strategy: { id: 1, name: 'Breakout', webhook_id: 'w1', is_active: true, is_intraday: true },
      mappings: [],
    })),
  },
}))

const NAMED = ['button-name', 'label', 'select-name', 'aria-valid-attr-value']

async function expectNamed(container: Element) {
  const results = await axe(container, { runOnly: { type: 'rule', values: NAMED } })
  expect(results).toHaveNoViolations()
}

beforeEach(() => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(JSON.stringify({ status: 'error' }), { status: 200 }))
  )
})

afterEach(() => vi.unstubAllGlobals())

describe('fields named for a screen reader', () => {
  it('on TradingView, with tabs that point at no missing panel', async () => {
    const { container } = render(<TradingView />)
    expect(await screen.findByRole('combobox', { name: 'Exchange' })).toBeInTheDocument()
    expect(screen.getByRole('combobox', { name: 'Product Type' })).toBeInTheDocument()
    await expectNamed(container)
  })

  it('on GoCharting', async () => {
    const { container } = render(<GoCharting />)
    for (const name of ['Exchange', 'Product Type', 'Action']) {
      expect(await screen.findByRole('combobox', { name })).toBeInTheDocument()
    }
    await expectNamed(container)
  })

  it('in the Telegram settings', async () => {
    const { container } = render(<TelegramConfig />)
    expect(await screen.findByRole('switch', { name: 'Broadcast Messages' })).toBeInTheDocument()
    expect(
      screen.getByRole('spinbutton', { name: 'Rate Limit (messages per minute)' })
    ).toBeInTheDocument()
    expect(screen.getByLabelText('Update Token (optional)')).toBeInTheDocument()
    await expectNamed(container)
  })

  it('on the Chartink symbols page', async () => {
    window.history.pushState({}, '', '/chartink/1/configure')
    const { container } = render(
      <Routes>
        <Route path="/chartink/:strategyId/configure" element={<ConfigureChartinkSymbols />} />
      </Routes>
    )
    for (const name of ['Search Symbol', 'Exchange', 'Product']) {
      expect(await screen.findByRole('combobox', { name })).toBeInTheDocument()
    }
    expect(screen.getByRole('spinbutton', { name: 'Quantity' })).toBeInTheDocument()
    await expectNamed(container)
  })
})
