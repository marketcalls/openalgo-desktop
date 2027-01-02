import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { BotJournal, JournalCall } from '@/api/agentJournal'
import { render, screen, userEvent, within } from '@/test/test-utils'
import { JournalTab } from './JournalTab'

const ORDER: JournalCall = {
  id: 1,
  at: '2026-12-04T03:45:00+00:00',
  tool: 'place_order',
  line: 'action=BUY quantity=50 symbol=NIFTY24DECFUT exchange=NFO',
  outcome: 'done',
  paper: true,
  order_ids: ['2512040001'],
  conversation_id: 12,
  chat: 'Morning plan',
  chat_deleted: false,
  imported: false,
}

function journal(fields: Partial<BotJournal> = {}): BotJournal {
  return {
    day: '2026-12-04',
    previous: '2026-12-03',
    next: '2026-12-05',
    calls: [],
    more_calls: false,
    replies: [],
    more_replies: false,
    spend: [],
    ...fields,
  }
}

const state = vi.hoisted(() => ({
  asked: [] as Array<string | null>,
  days: {} as Record<string, BotJournal>,
}))

vi.mock('@/api/agentJournal', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentJournal')>()),
  getBotJournal: async (_owner: unknown, day: string | null) => {
    state.asked.push(day)
    return state.days[day ?? 'today']
  },
}))

function renderJournal() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <JournalTab bot={{ id: 7, name: 'Options desk', color: null }} />
    </QueryClientProvider>
  )
}

function section(name: string): HTMLElement {
  return screen.getByRole('region', { name })
}

describe('the journal', () => {
  beforeEach(() => {
    state.asked = []
    state.days = {}
  })

  it("shows a day's changes, answers and spend", async () => {
    state.days.today = journal({
      next: null,
      calls: [ORDER],
      replies: [
        {
          id: 41,
          at: '2026-12-04T03:46:00+00:00',
          conversation_id: 12,
          chat: 'Morning plan',
          text: 'Bought 50 NIFTY futures.',
          tools: ['place_order'],
        },
      ],
      spend: [
        {
          kind: 'turn',
          billing: 'metered',
          calls: 2,
          unpriced: 0,
          input_tokens: 2400,
          output_tokens: 600,
          cost_usd: 0.04,
        },
      ],
    })
    renderJournal()

    expect(await screen.findByText('Today')).toBeInTheDocument()
    const changes = section('Changes it made')
    expect(within(changes).getByText('09:15')).toBeInTheDocument()
    expect(within(changes).getByText('Done')).toBeInTheDocument()
    expect(within(changes).getByText('Sandbox')).toBeInTheDocument()
    expect(within(changes).getByText(/order 2512040001/)).toBeInTheDocument()
    expect(within(section('Answers')).getByText('Bought 50 NIFTY futures.')).toBeInTheDocument()
    expect(within(section('Spend')).getByText('$0.0400')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next day' })).toBeDisabled()
  })

  it('steps back a day and returns to today', async () => {
    state.days.today = journal({ day: '2026-12-07', previous: '2026-12-06', next: null })
    state.days['2026-12-06'] = journal({
      day: '2026-12-06',
      previous: '2026-12-05',
      next: '2026-12-07',
    })
    const user = userEvent.setup()
    renderJournal()

    await screen.findByText('Today')
    await user.click(screen.getByRole('button', { name: 'Previous day' }))

    expect(await screen.findByText('Sun, 6 Dec, 2026')).toBeInTheDocument()
    expect(state.asked).toEqual([null, '2026-12-06'])
    await user.click(screen.getByRole('button', { name: 'Today' }))
    expect(await screen.findByText('Today')).toBeInTheDocument()
  })

  it('names a deleted chat and links the others', async () => {
    state.days.today = journal({
      next: null,
      calls: [
        ORDER,
        {
          ...ORDER,
          id: 2,
          outcome: 'blocked',
          conversation_id: null,
          chat: null,
          chat_deleted: true,
        },
      ],
    })
    renderJournal()

    expect(await screen.findByText('a deleted chat')).toBeInTheDocument()
    expect(screen.getByText('Blocked by a risk limit')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Morning plan' })).toHaveAttribute(
      'href',
      '/agent/c/12'
    )
  })

  it('says when an order was not confirmed and when nobody answered', async () => {
    state.days.today = journal({
      next: null,
      calls: [
        { ...ORDER, outcome: 'unknown', paper: false },
        { ...ORDER, id: 2, tool: 'approval', outcome: 'unanswered', paper: null, line: '' },
      ],
    })
    renderJournal()

    const [lost, left] = await screen.findAllByRole('listitem')
    expect(within(lost).getByText('Not confirmed: check the order book')).toBeInTheDocument()
    expect(within(lost).getByText('Live')).toBeInTheDocument()
    expect(within(left).getByText('You did not answer')).toBeInTheDocument()
    expect(within(left).queryByText(/Live|Sandbox/)).toBeNull()
  })

  it.each([
    ['kept_nothing', 'Kept nothing: this chat has read text from outside OpenAlgo'],
    ['kept_nothing_skill', 'Kept nothing: this bot uses a skill you uploaded'],
    ['kept_nothing_file', 'Kept nothing: this bot holds something from a file you imported'],
  ] as const)('says when noticing kept nothing of a chat, and why (%s)', async (outcome, says) => {
    const passedOver = { tool: 'noticing', line: 'messages=6', paper: null, order_ids: [] }
    state.days.today = journal({
      next: null,
      calls: [{ ...ORDER, ...passedOver, outcome }],
    })
    renderJournal()

    const row = await screen.findByRole('listitem')
    expect(within(row).getByText(says)).toBeInTheDocument()
    expect(within(row).getByRole('link', { name: 'Morning plan' })).toBeInTheDocument()
  })

  it('marks an entry brought with an agent file, beside an own entry of the same id', async () => {
    state.days.today = journal({
      next: null,
      calls: [ORDER, { ...ORDER, conversation_id: null, chat: 'Old desk', imported: true }],
    })
    renderJournal()

    expect(
      await screen.findByText(/Imported, from the chat Old desk, order 2512040001/)
    ).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Morning plan' })).toBeInTheDocument()
    expect(screen.getAllByText('place_order')).toHaveLength(2)
  })

  it('says when a day is empty', async () => {
    state.days.today = journal({ next: null })
    renderJournal()

    expect(await screen.findByText('No orders or other changes.')).toBeInTheDocument()
    expect(screen.getByText('No answers.')).toBeInTheDocument()
    expect(screen.getByText('Nothing spent.')).toBeInTheDocument()
  })
})
