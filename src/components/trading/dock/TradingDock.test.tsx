/**
 * Desktop: Close in the dock acts only in the mode the dock shows. The mode
 * can change somewhere else (Telegram, the API, another device) before this
 * window hears of it, so the request says which mode it is meant for, and a
 * question asked in the one mode is never answered in the other.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { type AppMode, useThemeStore } from '@/stores/themeStore'
import { act, render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import type { DockTab } from './dockState'
import { TradingDock } from './TradingDock'

const fake = vi.hoisted(() => ({
  api: {
    getOrders: vi.fn(),
    getPositions: vi.fn(),
    getTrades: vi.fn(),
    cancelAllOrders: vi.fn(),
    closePosition: vi.fn(),
    closeAllPositions: vi.fn(),
    getRunningPositions: vi.fn(),
  },
  showToast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
  warning: vi.fn(),
}))
vi.mock('@/api/trading', () => ({ tradingApi: fake.api }))
vi.mock('@/utils/toast', () => ({ showToast: fake.showToast, toast: { warning: fake.warning } }))
vi.mock('@/hooks/useLivePrice', () => ({
  useLivePrice: (data: unknown) => ({ data, isLive: false }),
}))

const SBIN = { symbol: 'SBIN', exchange: 'NSE', product: 'MIS', quantity: 100, ltp: 800 }
const ORDER = { ...SBIN, orderid: '1', action: 'BUY', pricetype: 'LIMIT', order_status: 'open' }
const theme = () => useThemeStore.getState()

/** What the server answers to a close meant for the mode it has left since. */
const refusal = (now: 'live' | 'sandbox', message: string) => ({
  response: { status: 409, data: { status: 'error', code: 'mode_changed', mode: now, message } },
})

async function open(tab: DockTab, appMode: AppMode) {
  useThemeStore.setState({ appMode })
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <TradingDock
        tab={tab}
        onTabChange={vi.fn()}
        apiKey="fixture"
        onPick={vi.fn()}
        activeSymbol={null}
        tradingLocked={() => false}
      />
    </QueryClientProvider>
  )
  await waitFor(() => expect(screen.getByRole('button', { name: 'Close all' })).toBeEnabled())
}
const question = () => screen.queryByRole('dialog')
const ask = async (button: string) => {
  await userEvent.click(screen.getByRole('button', { name: button }))
  return within(await screen.findByRole('dialog'))
}
const CLOSE = [
  ['Close on a row', 'Close MIS position in SBIN', 'Close position'],
  ['Close all', 'Close all', 'Close all positions'],
] as const

beforeEach(() => {
  vi.clearAllMocks()
  fake.api.getOrders.mockResolvedValue({ status: 'success', data: { orders: [ORDER] } })
  fake.api.getPositions.mockResolvedValue({ status: 'success', data: [SBIN] })
  fake.api.getTrades.mockResolvedValue({ status: 'success', data: [] })
  fake.api.closePosition.mockResolvedValue({ status: 'success' })
  fake.api.closeAllPositions.mockResolvedValue({ status: 'success' })
  fake.api.getRunningPositions.mockImplementation((mode) =>
    Promise.resolve({ status: 'success', mode, held: [], unread: [] })
  )
})

/** The mode each close named, whichever button sent it. */
const namedModes = () =>
  [...fake.api.closePosition.mock.calls, ...fake.api.closeAllPositions.mock.calls].map((call) =>
    call.at(-1)
  )

describe.each(CLOSE)('%s', (_, button, confirm) => {
  it.each([
    ['live', 'live'],
    ['analyzer', 'sandbox'],
  ] as const)('names the mode the dock shows (%s)', async (appMode, named) => {
    await open('positions', appMode)
    await userEvent.click((await ask(button)).getByRole('button', { name: confirm }))
    await waitFor(() => expect(namedModes()).toEqual([named]))
  })

  it.each([
    ['analyzer', 'live', 'OpenAlgo is now in Live mode. Nothing was closed.'],
    ['live', 'sandbox', 'OpenAlgo is now in Sandbox mode. Nothing was closed.'],
  ] as const)(
    'refused in %s, says so and shows the mode OpenAlgo is in',
    async (shown, now, said) => {
      await open('positions', shown)
      fake.api.closePosition.mockRejectedValue(refusal(now, said))
      fake.api.closeAllPositions.mockRejectedValue(refusal(now, said))
      await userEvent.click((await ask(button)).getByRole('button', { name: confirm }))
      // The plain toast: the order messages can be switched off, and this one says nothing was closed.
      await waitFor(() => expect(fake.warning.mock.calls).toEqual([[said]]))
      expect(theme().appMode).toBe(now === 'live' ? 'live' : 'analyzer')
      expect(fake.showToast.error).not.toHaveBeenCalled()
    }
  )

  it('takes its question back when OpenAlgo changes the mode, and says so', async () => {
    await open('positions', 'analyzer')
    await ask(button)
    await act(async () => theme().setAppMode('live'))
    expect(question()).toBeNull()
    expect(fake.warning.mock.calls).toEqual([
      ['OpenAlgo changed to Live while you were asked about Sandbox. Nothing was sent.'],
    ])
    expect(namedModes()).toEqual([])
  })
})

it('says nothing of a change of mode while no question is open', async () => {
  await open('positions', 'analyzer')
  await userEvent.click((await ask('Close all')).getByRole('button', { name: 'Keep' }))
  await act(async () => theme().setAppMode('live'))
  expect(fake.warning).not.toHaveBeenCalled()
})

it('takes back the question of Cancel all too: those are the orders of the other mode', async () => {
  await open('orders', 'analyzer')
  await ask('Cancel all')
  await act(async () => theme().setAppMode('live'))
  expect(question()).toBeNull()
  expect(fake.api.cancelAllOrders).not.toHaveBeenCalled()
})

// A strategy that runs does not hear of a close from the dock, so the question names it.
describe('the question before a close', () => {
  const holding = { ...SBIN, kind: 'strategy', name: 'EMA Cross', strategy_id: 7, stage: 'holds' }

  it.each([
    ['Close MIS position in SBIN', 'live', 'live', 'this position'],
    ['Close MIS position in SBIN', 'analyzer', 'sandbox', 'this position'],
    ['Close all', 'live', 'live', 'a position'],
    ['Close all', 'analyzer', 'sandbox', 'a position'],
  ] as const)('%s names the running strategy in %s', async (button, appMode, mode, what) => {
    fake.api.getRunningPositions.mockResolvedValue({
      status: 'success',
      mode,
      held: [holding],
      unread: [],
    })
    await open('positions', appMode)
    const asked = await ask(button)
    expect(
      await asked.findByText(new RegExp(`^EMA Cross is running and still holds ${what}\\.`))
    ).toHaveTextContent('use Close leg or Stop on the page of EMA Cross instead')
    expect(fake.api.getRunningPositions.mock.calls).toEqual([[mode]])
    expect(namedModes()).toEqual([])
  })

  // Nubra has one word for all that is carried: the strategy's NRML position is a CNC row there.
  it('names the running strategy of a carried option that the broker shows as CNC', async () => {
    const option = { symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' }
    const row = { ...SBIN, ...option, product: 'CNC' }
    fake.api.getPositions.mockResolvedValue({ status: 'success', data: [row] })
    fake.api.getRunningPositions.mockResolvedValue({
      status: 'success',
      mode: 'live',
      held: [{ ...holding, ...option, product: 'NRML' }],
      unread: [],
    })
    await open('positions', 'live')
    const asked = await ask(`Close CNC position in ${option.symbol}`)
    expect(
      await asked.findByText(/^EMA Cross is running and still holds this position\./)
    ).toBeInTheDocument()
  })

  it('says so when that could not be read', async () => {
    fake.api.getRunningPositions.mockRejectedValue(new Error('Network Error'))
    await open('positions', 'live')
    const asked = await ask('Close MIS position in SBIN')
    expect(
      await asked.findByText(/^OpenAlgo could not read whether a running strategy holds this/)
    ).toBeInTheDocument()
  })
})
