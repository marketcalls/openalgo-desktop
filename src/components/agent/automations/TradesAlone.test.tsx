import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentSettings } from '@/api/agent'
import type {
  Routine,
  RoutineRun,
  RoutineTexts,
  RoutineTextsAsked,
  RoutineValues,
} from '@/api/agentRoutines'
import { axe } from '@/test/a11y-utils'
import { routine, routineRun, WEEKDAYS_PREVIEW } from '@/test/automationFixtures'
import { renderWithQuery } from '@/test/queryRender'
import { AutomationEditor } from './AutomationEditor'
import { AutomationPanel } from './AutomationPanel'

const server = vi.hoisted(() => ({
  runs: [] as RoutineRun[],
  settings: {} as Partial<AgentSettings> | null,
  /** What the server reads of the texts on the page; as they stand where it says nothing. */
  reads: {} as Partial<RoutineTexts> | null,
  asked: [] as RoutineTextsAsked[],
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listReportChannels: async () => [],
  getSettings: async () => {
    if (!server.settings) throw new Error('No answer')
    return { data: server.settings }
  },
}))

vi.mock('@/api/agentRoutines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentRoutines')>()),
  previewSchedule: async () => WEEKDAYS_PREVIEW,
  listRoutineRuns: async () => server.runs,
  readRoutineTexts: async (asked: RoutineTextsAsked) => {
    server.asked.push(asked)
    if (!server.reads) throw new Error('No answer')
    return { name: asked.name, task: asked.task, refused: null, ...server.reads }
  },
}))

const ALONE = routine(3, {
  options: { web_search: false, trading_enabled: true, may_trade: true, report_to: 'main' },
})

function renderEditor(stored: Routine | null = null, holdsAFile = false) {
  const onSave = vi.fn<(values: RoutineValues, onError: (message: string) => void) => void>()
  renderWithQuery(
    <AutomationEditor
      routine={stored}
      botName="Options desk"
      holdsAFile={holdsAFile}
      saving={false}
      onSave={onSave}
      onClose={vi.fn()}
    />
  )
  return onSave
}

const alone = () => screen.getByLabelText('May trade on its own')
const dialog = () =>
  screen.findByRole('alertdialog', { name: 'Let this automation trade on its own?' })

const yes = (asked: HTMLElement) =>
  within(asked).findByRole('button', { name: 'Let it trade on its own' })

async function saysYes(user: ReturnType<typeof userEvent.setup>) {
  const button = await yes(await dialog())
  await waitFor(() => expect(button).toBeEnabled())
  await user.click(button)
}

beforeEach(() => {
  server.runs = []
  server.reads = {}
  server.asked = []
  server.settings = {
    max_orders_per_session: 20,
    max_order_quantity: 10000,
    max_order_value: '500000.00',
    max_price_deviation_pct: '5',
    max_funds_utilization_pct: '100',
    symbol_allowlist: [],
    symbol_blocklist: [],
    allow_bulk_destructive: false,
  }
})

describe('the switch that lets an automation trade on its own', () => {
  it('turns on only once its dialog is answered with yes, and is sent with that answer', async () => {
    const user = userEvent.setup()
    const onSave = renderEditor()
    await user.type(screen.getByLabelText('Name'), 'Open')
    await user.type(screen.getByLabelText('What to do each run'), 'Buy one at the open')
    expect(screen.queryByLabelText('May trade on its own')).toBeNull()
    await user.click(screen.getByLabelText('May offer orders'))

    await user.click(alone())
    const asked = await dialog()
    for (const says of [
      /nobody is asked, also while you are away/,
      /real orders with real money/,
      /more than 5 minutes late, and 15 minutes after a run's time/,
      /anything from outside OpenAlgo: a web page, a search result, a connector or a file/,
      /check the order book/,
      /Pause all or the kill switch stops it at once/,
    ]) {
      expect(within(asked).getByText(says)).toBeInTheDocument()
    }
    await user.click(within(asked).getByRole('button', { name: 'Keep asking me' }))
    expect(alone()).not.toBeChecked()
    expect(screen.getByText(/Every order still waits for you/)).toBeInTheDocument()

    await user.click(alone())
    await saysYes(user)
    expect(alone()).toBeChecked()
    expect(screen.queryByText(/Every order still waits for you/)).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Add automation' }))
    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      options: { trading_enabled: true, may_trade: true },
      confirms_trading_alone: true,
    })
  })

  it('shows the whole task, the bot and the schedule, and in numbers what it can do at most', async () => {
    const user = userEvent.setup()
    const task = `Buy one at the open.\n${'Look at SBIN. '.repeat(60)}\nThen sell all.`
    const stored = routine(3, {
      task,
      options: { web_search: false, trading_enabled: true },
      ai_runs_per_day: 24,
    })
    const onSave = renderEditor(stored)
    await user.click(alone())

    const asked = await dialog()
    expect(within(asked).getByText('Options desk')).toBeInTheDocument()
    expect(
      await within(asked).findByText('Weekdays at 09:20 IST, on trading days')
    ).toBeInTheDocument()
    expect(within(asked).getByText(/^Buy one at the open\./)).toHaveTextContent(task, {
      normalizeWhitespace: false,
    })
    expect(within(asked).getByText(stored.name)).toBeInTheDocument()
    expect(server.asked).toEqual([{ id: stored.id, name: stored.name, task }])
    for (const says of [
      'Up to 10 order calls in a run and up to 1 run a day: up to 10 order calls in a day.',
      /Your limit of 20 orders in one chat starts again with each run. No limit adds up/,
      /at most ₹5,00,000, with a quantity of at most 10,000/,
      /No limit on your funds is set/,
      /No list of allowed symbols is set, so it may trade every symbol/,
      /Both are off in your Agent settings, so it can do neither/,
    ]) {
      expect(await within(asked).findByText(says)).toBeInTheDocument()
    }

    await saysYes(user)
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      confirms_trading_alone: true,
      as_of: stored.updated_at,
    })
  })

  it('shows a text that hides something as the server writes it out, and takes no yes to it', async () => {
    const refused = 'The task of this automation holds an invisible character (U+202E on line 1).'
    server.reads = { task: 'Sell<U+202E> all.', refused }
    const user = userEvent.setup()
    const stored = {
      task: 'Sell\u202e all.',
      options: { web_search: false, trading_enabled: true },
    }
    renderEditor(routine(3, stored))
    await user.click(alone())

    const asked = await dialog()
    expect(await within(asked).findByText('Sell<U+202E> all.')).toBeInTheDocument()
    expect(within(asked).getByRole('alert')).toHaveTextContent(refused)
    expect(await within(asked).findByText(/Up to 10 order calls in a run/)).toBeInTheDocument()
    expect(await yes(asked)).toBeDisabled()
  })

  it('takes no yes while the server cannot read its task', async () => {
    server.reads = null
    const user = userEvent.setup()
    renderEditor(routine(3, { options: { web_search: false, trading_enabled: true } }))
    await user.click(alone())
    const asked = await dialog()
    expect(await within(asked).findByRole('alert')).toHaveTextContent('Its task could not be read')
    expect(await within(asked).findByText(/Up to 10 order calls in a run/)).toBeInTheDocument()
    expect(await yes(asked)).toBeDisabled()
  })

  it('takes no yes before there is a task to read', async () => {
    const user = userEvent.setup()
    renderEditor()
    await user.click(screen.getByLabelText('May offer orders'))
    await user.click(alone())
    const asked = await dialog()
    expect(await within(asked).findByRole('alert')).toHaveTextContent('Write what it does each run')
    expect(await within(asked).findByText(/Up to 10 order calls in a run/)).toBeInTheDocument()
    expect(await yes(asked)).toBeDisabled()
  })

  it('takes no yes while the order limits cannot be read', async () => {
    server.settings = null
    const user = userEvent.setup()
    renderEditor(routine(3, { options: { web_search: false, trading_enabled: true } }))
    await user.click(alone())
    const asked = await dialog()
    expect(await within(asked).findByRole('alert')).toHaveTextContent(
      'Your order limits could not be read'
    )
    expect(await yes(asked)).toBeDisabled()
  })

  it('says beside it that what a run reads from outside ends it, and what the web does to that', async () => {
    const user = userEvent.setup()
    renderEditor(ALONE)

    expect(screen.getByText(/once a run has read anything from outside OpenAlgo/)).toBeVisible()
    expect(screen.queryByText(/It may also search the web/)).toBeNull()
    await user.click(screen.getByLabelText('May search the web'))
    expect(screen.getByText(/It may also search the web: once a run has read/)).toBeVisible()
  })

  it('goes off without a question, and with the switch for orders', async () => {
    const user = userEvent.setup()
    const onSave = renderEditor(ALONE)
    const offers = screen.getByLabelText('May offer orders')

    await user.click(alone())
    expect(alone()).not.toBeChecked()
    expect(screen.queryByRole('alertdialog')).toBeNull()

    await user.click(alone())
    await saysYes(user)
    await user.click(offers)
    await user.click(offers)
    expect(alone()).not.toBeChecked()

    await user.click(screen.getByRole('button', { name: 'Save' }))
    const sent = onSave.mock.calls[0]?.[0]
    expect(sent?.options).not.toHaveProperty('may_trade')
    expect(sent).not.toHaveProperty('confirms_trading_alone')
  })

  it('stays off for a bot that holds something from a file, and says why and who can have it', async () => {
    const user = userEvent.setup()
    renderEditor(routine(3, { options: { web_search: false, trading_enabled: true } }), true)

    expect(alone()).toBeDisabled()
    expect(screen.getByText(/came from a file you imported/)).toHaveTextContent(
      'An automation of a bot you made here can have this switch.'
    )
    await user.click(alone())
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('is not offered to an automation that something else starts, or that watches a page', async () => {
    const user = userEvent.setup()
    renderEditor()
    await user.click(screen.getByLabelText('May offer orders'))
    expect(alone()).toBeInTheDocument()

    await user.click(screen.getByRole('tab', { name: 'Webhook' }))
    expect(screen.queryByLabelText('May trade on its own')).toBeNull()
    await user.click(screen.getByRole('tab', { name: 'Schedule' }))
    await user.click(screen.getByRole('radio', { name: /Check then AI/ }))
    expect(screen.queryByLabelText('May trade on its own')).toBeNull()
  })

  it('has no accessibility findings, its dialog included', async () => {
    const user = userEvent.setup()
    renderEditor(routine(3, { options: { web_search: true, trading_enabled: true } }))
    await user.click(alone())
    const asked = await dialog()
    await within(asked).findByText(/Up to 10 order calls in a run/)
    expect(await axe(asked)).toHaveNoViolations()
  })
})

describe('the card of an automation that trades on its own', () => {
  it('says so, and lists the orders of a run as placed with nobody asked', async () => {
    const order = { call: 'place_order', sandbox: false }
    server.runs = [
      routineRun({
        orders: [
          { ...order, result: 'done', line: 'BUY 1 SBIN on NSE: done, order 77' },
          { ...order, result: 'unknown', line: 'BUY 1 INFY on NSE: no answer came' },
        ],
      }),
      routineRun({ id: 2 }),
    ]
    const noop = () => {}
    renderWithQuery(
      <AutomationPanel
        routine={ALONE}
        address={null}
        onAddressDone={noop}
        on
        switching={false}
        starting={false}
        undoing={false}
        replacing={false}
        refusal={null}
        onRun={noop}
        onToggle={noop}
        onApproveCode={() => {}}
        onEdit={noop}
        onUndo={noop}
        onDelete={noop}
        onReplaceAddress={noop}
        onOpenChat={noop}
      />
    )

    expect(screen.getByText('Trades on its own')).toBeInTheDocument()
    expect(screen.queryByText(/each for you to approve/)).toBeNull()
    expect(await screen.findAllByText('Placed on its own, nobody was asked:')).toHaveLength(1)
    expect(screen.getByText('BUY 1 SBIN on NSE: done, order 77')).not.toHaveClass('text-loss')
    expect(screen.getByText('BUY 1 INFY on NSE: no answer came')).toHaveClass('text-loss')
  })
})
