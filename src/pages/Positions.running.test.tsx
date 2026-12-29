/** Desktop: Close on the Positions page asks first while a running strategy holds the position. */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import type { Position, RunningHolding, StrategyLeg } from '@/types/trading'

const mocks = vi.hoisted(() => ({
  getPositions: vi.fn(),
  closePosition: vi.fn(),
  closeAllPositions: vi.fn(),
  getPositionStrategies: vi.fn(),
  getRunningPositions: vi.fn(),
}))
vi.mock('@/api/trading', () => ({ tradingApi: mocks }))
const told = vi.hoisted(() => vi.fn())
vi.mock('@/utils/toast', () => ({
  showToast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
  toast: { warning: told },
}))
vi.mock('@/stores/authStore', () => ({
  useAuthStore: () => ({ apiKey: 'test-api-key', user: { broker: 'zerodha' } }),
}))
vi.mock('@/hooks/useLivePrice', () => ({
  useLivePrice: (positions: Position[]) => ({
    data: positions,
    isLive: false,
    isPaused: false,
    multiQuotes: new Map(),
  }),
}))
vi.mock('@/hooks/useOrderEventRefresh', () => ({ useOrderEventRefresh: vi.fn() }))
vi.mock('@/hooks/useSupportedExchanges', () => ({
  useSupportedExchanges: () => ({ isCrypto: false }),
}))

import { useThemeStore } from '@/stores/themeStore'
import Positions from './Positions'

const SBIN: Position = {
  symbol: 'SBIN',
  exchange: 'NSE',
  product: 'MIS',
  quantity: 100,
  average_price: 800,
  ltp: 820,
  pnl: 2000,
  pnlpercent: 2.5,
}
const share = (strategy: string, quantity: number): StrategyLeg => ({
  symbol: 'SBIN',
  exchange: 'NSE',
  product: 'MIS',
  strategy,
  name: strategy,
  manual: false,
  quantity,
  newest: quantity,
  average_price: 800,
  today_realized_pnl: 0,
  alone: true,
  own_figures: false,
  confirmed: true,
})
const held = (name: string, more: Partial<RunningHolding> = {}): RunningHolding => ({
  kind: 'strategy',
  name,
  strategy_id: 7,
  symbol: 'SBIN',
  exchange: 'NSE',
  product: 'MIS',
  quantity: 100,
  stage: 'holds',
  ...more,
})
const running = (...holdings: RunningHolding[]) =>
  mocks.getRunningPositions.mockImplementation((mode) =>
    Promise.resolve({ status: 'success', mode, held: holdings, unread: [] })
  )

async function open(
  legs: StrategyLeg[] = [share('EMA Cross', 100)],
  sandbox = false,
  others: Position[] = []
) {
  useThemeStore.setState({ appMode: sandbox ? 'analyzer' : 'live' })
  const mode = sandbox ? { mode: 'analyze' } : {}
  mocks.getPositions.mockResolvedValue({ status: 'success', data: [SBIN, ...others], ...mode })
  mocks.getPositionStrategies.mockImplementation((asked) =>
    Promise.resolve({ status: 'success', mode: asked, legs, undecided: [] })
  )
  render(<Positions />)
  await screen.findByText('SBIN')
  await waitFor(() => expect(screen.queryByText('Reading the strategy')).not.toBeInTheDocument())
}
const closeOf = (symbol: string) => {
  const row = screen.getByText(symbol).closest('tr') as HTMLElement
  return within(row).getByRole('button', { name: /close/i })
}
const pressClose = (symbol = 'SBIN') => userEvent.click(closeOf(symbol))

beforeEach(() => {
  vi.clearAllMocks()
  localStorage.clear()
  mocks.closePosition.mockResolvedValue({ status: 'success' })
  mocks.closeAllPositions.mockResolvedValue({ status: 'success' })
  running()
})

describe('Close on a position that a running strategy holds', () => {
  it.each([
    ['live', false],
    ['sandbox', true],
  ] as const)('asks first in %s, also with one holder, and names it', async (mode, sandbox) => {
    running(held('EMA Cross'))
    await open(undefined, sandbox)
    await pressClose()

    const question = await screen.findByRole('dialog')
    expect(question).toHaveTextContent('EMA Cross is running and still holds this position.')
    expect(question).toHaveTextContent('can sell the same quantity again')
    expect(question).toHaveTextContent('use Close leg or Stop on the page of EMA Cross instead')
    expect(mocks.closePosition).not.toHaveBeenCalled()
    expect(mocks.getRunningPositions).toHaveBeenLastCalledWith(mode)

    await userEvent.click(within(question).getByRole('button', { name: 'Close whole position' }))
    await waitFor(() =>
      expect(mocks.closePosition.mock.calls).toEqual([['SBIN', 'NSE', 'MIS', mode]])
    )
  })

  // Nubra has one word for all that is carried: the strategy's NRML position is a CNC row there.
  it('asks for a carried option whichever word the broker has for it', async () => {
    const option = { symbol: 'NIFTY06OCT2622000CE', exchange: 'NFO' }
    running(held('Iron Fly', { ...option, product: 'NRML', quantity: 65 }))
    await open(undefined, false, [{ ...SBIN, ...option, product: 'CNC', quantity: 65 }])
    await pressClose(option.symbol)
    expect(await screen.findByRole('dialog')).toHaveTextContent(
      'Iron Fly is running and still holds this position.'
    )
    expect(mocks.closePosition).not.toHaveBeenCalled()
  })

  it('goes by what runs, not by who the book names', async () => {
    running(held('Breakout', { kind: 'openscript', strategy_id: null }))
    await open([])
    await pressClose()
    expect(await screen.findByRole('dialog')).toHaveTextContent(
      'The OpenScript strategy Breakout is running and still holds this position.'
    )
  })

  it('Cancel closes nothing', async () => {
    running(held('EMA Cross'))
    await open()
    await pressClose()
    await userEvent.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' })
    )
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(mocks.closePosition).not.toHaveBeenCalled()
  })

  it('asks once when others hold a part of it too', async () => {
    running(held('EMA Cross', { quantity: 60 }))
    await open([share('EMA Cross', 60), share('RSI Dip', 40)])
    await pressClose()
    const question = await screen.findByRole('dialog')
    expect(question).toHaveTextContent('EMA Cross is running and still holds this position.')
    expect(question).toHaveTextContent('RSI Dip 40')
    await userEvent.click(within(question).getByRole('button', { name: 'Close whole position' }))
    await waitFor(() => expect(mocks.closePosition).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('asks when that could not be read, and never closes without a word', async () => {
    mocks.getRunningPositions.mockRejectedValue(new Error('Network Error'))
    await open()
    await pressClose()
    expect(await screen.findByRole('dialog')).toHaveTextContent(
      'OpenAlgo could not read whether a running strategy holds this position.'
    )
    expect(mocks.closePosition).not.toHaveBeenCalled()
  })

  it('closes at once when what runs holds something else', async () => {
    running(held('EMA Cross', { symbol: 'INFY' }))
    await open()
    await pressClose()
    await waitFor(() => expect(mocks.closePosition).toHaveBeenCalledTimes(1))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('sends one close for a second press while it reads', async () => {
    let answer: (value: unknown) => void = () => {}
    mocks.getRunningPositions.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      })
    )
    await open()
    await pressClose()
    await pressClose()
    answer({ status: 'success', mode: 'live', held: [], unread: [] })
    await waitFor(() => expect(mocks.closePosition).toHaveBeenCalledTimes(1))
    expect(mocks.getRunningPositions).toHaveBeenCalledTimes(1)
  })
})

/** Both are pressed before the first has been checked, so both answers come with a question. */
describe('a second Close while the first is being checked', () => {
  const answers: Array<() => void> = []
  const pressBoth = async () => {
    answers.length = 0
    const both = [held('EMA Cross'), held('Swing', { symbol: 'INFY' })]
    mocks.getRunningPositions.mockImplementation(
      (mode) =>
        new Promise((resolve) => {
          answers.push(() => resolve({ status: 'success', mode, held: both, unread: [] }))
        })
    )
    await open(undefined, false, [{ ...SBIN, symbol: 'INFY' }])
    await pressClose('SBIN')
    await pressClose('INFY')
    expect(answers).toHaveLength(2)
    answers[0]()
    const question = await screen.findByRole('dialog')
    answers[1]()
    await waitFor(() => expect(mocks.getRunningPositions).toHaveBeenCalledTimes(2))
    return question
  }

  it('leaves the open question as it is, and says afterwards what was not closed', async () => {
    const question = await pressBoth()
    expect(question).toHaveTextContent('Close the whole SBIN position')
    expect(told).not.toHaveBeenCalled()
    await userEvent.click(within(question).getByRole('button', { name: 'Close whole position' }))
    await waitFor(() =>
      expect(mocks.closePosition.mock.calls).toEqual([['SBIN', 'NSE', 'MIS', 'live']])
    )
    await waitFor(() =>
      expect(told.mock.calls).toEqual([
        ['INFY was not closed, because another question was open. Press Close on it again.'],
      ])
    )
  })

  it('asks about it when it is pressed again', async () => {
    const question = await pressBoth()
    await userEvent.click(within(question).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(told).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(closeOf('SBIN')).toHaveFocus()

    await pressClose('INFY')
    answers[2]()
    expect(await screen.findByRole('dialog')).toHaveTextContent('Close the whole INFY position')
    expect(told).toHaveBeenCalledTimes(1)
    expect(mocks.closePosition).not.toHaveBeenCalled()
  })
})

describe('Close All', () => {
  const askAll = async () => {
    await userEvent.click(screen.getByRole('button', { name: 'Close All' }))
    return screen.findByRole('dialog')
  }

  it('names every running strategy that holds a position', async () => {
    running(held('EMA Cross'), held('Swing', { symbol: 'INFY' }))
    await open()
    const question = await askAll()
    expect(
      await within(question).findByText(/^EMA Cross and Swing are running and still hold/)
    ).toBeInTheDocument()
  })

  it('says that it reads them, and that it could not', async () => {
    let fail: (reason: Error) => void = () => {}
    mocks.getRunningPositions.mockReturnValue(
      new Promise((_, reject) => {
        fail = reject
      })
    )
    await open()
    const question = await askAll()
    expect(question).toHaveTextContent('OpenAlgo is checking whether a running strategy holds')
    fail(new Error('Network Error'))
    expect(
      await within(question).findByText(/^OpenAlgo could not read whether a running strategy/)
    ).toBeInTheDocument()
  })

  it('says nothing of them when none holds a position', async () => {
    await open()
    const question = await askAll()
    await waitFor(() => expect(question).not.toHaveTextContent('running strategy'))
    expect(question).not.toHaveTextContent('is running')
  })
})
