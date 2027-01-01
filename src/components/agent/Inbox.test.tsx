import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import type { BotListing, InboxAnswer, InboxItem, InboxView } from '@/api/agent'
import type { UseInboxResult } from '@/lib/agent/inbox'
import { axe } from '@/test/a11y-utils'
import { builtinBot } from '@/test/botFixtures'
import { InboxButton, InboxPanel } from './Inbox'

const listed = vi.hoisted(() => ({ view: { rows: [], count: 0 } as InboxView }))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  getInbox: async () => listed.view,
}))

const BOTS = {
  bots: [{ id: 3, name: 'Desk' }],
  builtin: builtinBot(),
  toolkits: [],
} as unknown as BotListing

function item(id: number, values: Partial<InboxItem> = {}): InboxItem {
  return {
    id,
    bot_id: 3,
    conversation_id: 40 + id,
    kind: 'approval',
    origin: 'routine',
    subject: 'Morning scan',
    text: 'Buy 10 INFY at market.',
    link: null,
    card: {
      source: 'api',
      requirements: [
        {
          id: `call-${id}`,
          tool_call_id: `call-${id}`,
          tool_name: 'place_order',
          args: { symbol: 'INFY', quantity: 10 },
          missing: [],
          kind: 'order',
          summary: 'Buy 10 INFY at market.',
        },
      ],
    },
    run_id: `run-${id}`,
    request_id: null,
    routine_id: null,
    state: 'open',
    expires_at: null,
    settled_at: null,
    outcome: null,
    created_at: '2026-12-07T03:51:00+00:00',
    ...values,
  }
}

function inbox(rows: InboxItem[], answers = true) {
  return {
    view: { rows, count: rows.length },
    ready: true,
    listError: null,
    retry: vi.fn(),
    error: null,
    sending: null,
    answer: vi.fn(async (_item: InboxItem, _answer: InboxAnswer) => answers),
    dismiss: vi.fn(async (_item: InboxItem) => answers),
  } satisfies UseInboxResult
}

function panel(state: UseInboxResult, onOpenChat = vi.fn(), onLeave = vi.fn()) {
  render(
    <MemoryRouter>
      <InboxPanel inbox={state} bots={BOTS} onOpenChat={onOpenChat} onLeave={onLeave} />
    </MemoryRouter>
  )
  return { onOpenChat, onLeave }
}

const open = (name: RegExp) => userEvent.click(screen.getByRole('button', { name }))

const armed = (name: string) =>
  waitFor(() => expect(screen.getByRole('button', { name })).toBeEnabled())

const openArmed = async (name: RegExp, action: string) => {
  await open(name)
  await armed(action)
}

const openToAnswer = async (name: RegExp) => {
  await open(name)
  await waitFor(() => expect(screen.getByRole('textbox')).toBeEnabled())
}

describe('InboxPanel', () => {
  it('lists what waits on the trader, each labelled by what it asks', () => {
    panel(
      inbox([
        item(1),
        item(2, { kind: 'question', card: { questions: [] } }),
        item(3, { kind: 'failed', bot_id: null, conversation_id: null, text: 'No API key.' }),
      ])
    )

    const [approval, question, failed] = screen.getAllByRole('listitem')
    expect(within(approval).getByText('Approve or reject')).toBeInTheDocument()
    expect(within(question).getByText('Question')).toBeInTheDocument()
    expect(within(failed).getByText('Could not run')).toBeInTheDocument()
    expect(within(failed).getByText('OpenAlgo')).toBeInTheDocument()
  })

  it('approves in place with a note, then opens the next item', async () => {
    const state = inbox([item(1), item(2, { subject: 'Evening scan' })])
    panel(state)

    await openArmed(/Morning scan/, 'Approve')
    await userEvent.type(screen.getByLabelText('A note for the bot'), 'Only this once')
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))

    expect(state.answer).toHaveBeenCalledWith(state.view.rows[0], {
      decision: 'approve',
      note: 'Only this once',
    })
    expect(await screen.findByRole('heading', { name: 'Evening scan' })).toBeInTheDocument()
  })

  it('goes back to the list once the last item is answered', async () => {
    const state = inbox([item(1)])
    panel(state)

    await openArmed(/Morning scan/, 'Reject')
    await userEvent.click(screen.getByRole('button', { name: 'Reject' }))

    expect(state.answer).toHaveBeenCalledWith(state.view.rows[0], { decision: 'reject' })
    expect(await screen.findByRole('list')).toBeInTheDocument()
  })

  it('stays on an item whose answer the server refused', async () => {
    const state = inbox([item(1), item(2, { subject: 'Evening scan' })], false)
    panel(state)

    await openArmed(/Morning scan/, 'Approve')
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))

    expect(screen.getByRole('heading', { name: 'Morning scan' })).toBeInTheDocument()
  })

  it('never offers Approve on a call that lacks an argument', async () => {
    const lacking = item(1)
    lacking.card.requirements = lacking.card.requirements?.map((requirement) => ({
      ...requirement,
      missing: ['quantity'],
    }))
    panel(inbox([lacking]))

    await openArmed(/Morning scan/, 'Reject')

    expect(screen.getByRole('button', { name: 'Approve' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Reject' })).toBeEnabled()
    expect(screen.getByText(/did not arrive \(quantity\)/)).toBeInTheDocument()
  })

  it("answers a routine report's question with the report shown above it", async () => {
    const asked = item(1, {
      kind: 'question',
      subject: 'Gap scan',
      text: 'Should I widen the band to 3%?',
      card: {
        questions: [{ question: 'Should I widen the band to 3%?', options: [] }],
        report: 'Nothing gapped more than 2% today.',
      },
      request_id: 'run-9',
    })
    const state = inbox([asked])
    panel(state)

    await openToAnswer(/Gap scan/)
    expect(screen.getByText('Nothing gapped more than 2% today.')).toBeInTheDocument()
    await userEvent.type(screen.getByRole('textbox'), 'Yes, 3%')
    await userEvent.keyboard('{Enter}')

    expect(state.answer).toHaveBeenCalledWith(asked, {
      text: 'Q: Should I widen the band to 3%?\nA: Yes, 3%',
      trading_enabled: false,
    })
  })

  it('says WhatsApp logged OpenAlgo out, links to the page that pairs it again and dismisses it', async () => {
    const lost = item(1, {
      kind: 'channel',
      origin: 'channel',
      bot_id: null,
      conversation_id: null,
      subject: 'WhatsApp logged OpenAlgo out',
      text: 'Nothing reaches WhatsApp until you pair the device again.',
      link: '/whatsapp',
      card: { fix: '/whatsapp', channel: 'whatsapp' },
      request_id: 'channel:whatsapp',
    })
    const state = inbox([lost])
    const { onLeave } = panel(state)

    const [row] = screen.getAllByRole('listitem')
    expect(within(row).getByText('WhatsApp')).toBeInTheDocument()
    expect(within(row).getByText('Alerts stopped')).toBeInTheDocument()
    await openArmed(/WhatsApp logged OpenAlgo out/, 'Dismiss')
    expect(screen.queryByRole('button', { name: 'Open the chat' })).toBeNull()
    const link = screen.getByRole('link', { name: 'Open the WhatsApp page' })
    expect(link).toHaveAttribute('href', '/whatsapp')
    await userEvent.click(link)
    expect(onLeave).toHaveBeenCalled()
    await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(state.dismiss).toHaveBeenCalledWith(lost)
  })

  it('draws an order as the chat does, and says where an approval sends it and when it expires', async () => {
    const waiting = item(1, { expires_at: '2026-12-07T04:00:00+00:00' })
    waiting.card.paper = true
    panel(inbox([waiting]))

    await openArmed(/Morning scan/, 'Approve')

    expect(screen.getByText('INFY')).toBeInTheDocument()
    expect(screen.queryByText(/"symbol":/)).toBeNull()
    expect(screen.getByText('This goes to the sandbox, not to your broker.')).toBeInTheDocument()
    expect(screen.getByText(/expires at Mon 7 Dec, 09:30 IST/)).toBeInTheDocument()
  })

  it('never offers Approve on a card that shows no call', async () => {
    panel(inbox([item(1, { card: { source: 'api' } })]))

    await openArmed(/Morning scan/, 'Reject')

    expect(screen.getByRole('button', { name: 'Approve' })).toBeDisabled()
  })

  it("links a sign-in to the connector's page, and to no other address", async () => {
    const waits = (id: number, link: string) =>
      item(id, { kind: 'sign_in', subject: `Sign in ${id}`, link, card: { fix: link } })
    const { onLeave } = panel(
      inbox([
        waits(1, '/agent/config/connectors/custom/acme'),
        waits(2, 'https://evil.example/agent/config/connectors/custom/acme'),
      ])
    )

    await open(/Sign in 2/)
    expect(screen.queryByRole('link')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: 'All items' }))
    await open(/Sign in 1/)
    const link = screen.getByRole('link', { name: "Open the connector's page" })
    expect(link).toHaveAttribute('href', '/agent/config/connectors/custom/acme')
    await userEvent.click(link)

    expect(onLeave).toHaveBeenCalled()
  })

  it('opens the chat an item belongs to', async () => {
    const { onOpenChat } = panel(inbox([item(1)]))

    await open(/Morning scan/)
    await userEvent.click(screen.getByRole('button', { name: 'Open the chat' }))

    expect(onOpenChat).toHaveBeenCalledWith(41)
  })

  it("opens an item asked beside the chart in the Charts page's panel", async () => {
    const { onOpenChat, onLeave } = panel(inbox([item(1, { surface: 'chart' })]))

    await openArmed(/Morning scan/, 'Approve')
    const link = screen.getByRole('link', { name: 'Open on the Charts page' })
    expect(link).toHaveAttribute('href', '/charts?agent_chat=41')
    expect(screen.queryByRole('button', { name: 'Open the chat' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled()
    await userEvent.click(link)

    expect(onLeave).toHaveBeenCalled()
    expect(onOpenChat).not.toHaveBeenCalled()
  })

  it('dismisses an item that asks no decision', async () => {
    const failed = item(1, { kind: 'failed', conversation_id: null, text: 'No API key.' })
    const state = inbox([failed])
    panel(state)

    await openArmed(/Morning scan/, 'Dismiss')
    await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }))

    expect(state.dismiss).toHaveBeenCalledWith(failed)
  })

  it('says what shows up here when nothing waits', () => {
    panel(inbox([]))

    expect(screen.getByText('Nothing waits on you.')).toBeInTheDocument()
  })

  it('approves only the item read when Approve is clicked twice fast, and arms the next after a pause', async () => {
    const state = inbox([item(1), item(2, { subject: 'Evening scan' })])
    panel(state)

    await openArmed(/Morning scan/, 'Approve')
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))
    await screen.findByRole('heading', { name: 'Evening scan' })
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))

    expect(state.answer).toHaveBeenCalledTimes(1)
    expect(state.answer).toHaveBeenCalledWith(state.view.rows[0], { decision: 'approve' })
    expect(screen.getByRole('button', { name: 'Approve' })).toBeDisabled()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled())
  })

  it('approves nothing when the click that opened an item from the list lands again on Approve', async () => {
    const state = inbox([item(1)])
    panel(state)

    await open(/Morning scan/)
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))

    expect(state.answer).not.toHaveBeenCalled()
    await armed('Approve')
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }))
    expect(state.answer).toHaveBeenCalledTimes(1)
  })

  it('keeps every action of an item off while its answer or dismissal is on its way', async () => {
    const failed = item(1, { kind: 'failed', conversation_id: null, text: 'No API key.' })
    panel({ ...inbox([failed, item(2, { subject: 'Evening scan' })]), sending: 1 })

    await open(/Morning scan/)

    expect(screen.getByRole('button', { name: 'Dismiss' })).toBeDisabled()
  })

  it('answers a question with trading on when the turn that asked had it on', async () => {
    const question = item(1, {
      kind: 'question',
      subject: 'Gap scan',
      card: { questions: [{ question: 'Buy the dip?', options: [] }], trading: true },
      request_id: 'run-9',
    })
    const state = inbox([question])
    panel(state)

    await openToAnswer(/Gap scan/)
    await userEvent.type(screen.getByRole('textbox'), 'Yes')
    await userEvent.keyboard('{Enter}')

    expect(state.answer).toHaveBeenCalledWith(question, {
      text: 'Q: Buy the dip?\nA: Yes',
      trading_enabled: true,
    })
  })

  it('says it is reading the inbox until the first read lands', () => {
    panel({ ...inbox([]), ready: false })

    expect(screen.getByRole('status')).toHaveTextContent('Reading the inbox')
    expect(screen.queryByText('Nothing waits on you.')).toBeNull()
  })

  it('says why the inbox could not be read, and reads it again', async () => {
    const state = { ...inbox([]), ready: false, listError: 'Could not read the inbox' }
    panel(state)

    expect(screen.getByRole('alert')).toHaveTextContent('Could not read the inbox')
    expect(screen.queryByText('Nothing waits on you.')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }))

    expect(state.retry).toHaveBeenCalled()
  })

  it('links a routine that could not run to its card on the Automations page', async () => {
    const { onLeave } = panel(
      inbox([
        item(1, {
          kind: 'failed',
          origin: 'routine',
          routine_id: 5,
          bot_id: null,
          conversation_id: null,
          text: 'No API key.',
        }),
        item(2, {
          kind: 'failed',
          origin: 'routine',
          routine_id: 6,
          subject: 'Evening scan',
          conversation_id: null,
        }),
      ])
    )

    await open(/Evening scan/)
    expect(screen.getByRole('link', { name: 'Open the automation' })).toHaveAttribute(
      'href',
      '/agent/automations/3?routine=6'
    )
    await userEvent.click(screen.getByRole('button', { name: 'All items' }))
    await open(/Morning scan/)
    const link = screen.getByRole('link', { name: 'Open the automation' })
    expect(link).toHaveAttribute('href', '/agent/automations/builtin?routine=5')
    await userEvent.click(link)

    expect(onLeave).toHaveBeenCalled()
  })

  it('moves focus to the next item after an answer and says which it is', async () => {
    panel(inbox([item(1), item(2, { subject: 'Evening scan' })]))

    await openArmed(/Morning scan/, 'Reject')
    await userEvent.click(screen.getByRole('button', { name: 'Reject' }))

    const heading = await screen.findByRole('heading', { name: 'Evening scan' })
    expect(heading).toHaveFocus()
    expect(screen.getByText('Sent. Next: Evening scan, from Desk.')).toBeInTheDocument()
  })

  it('takes focus back to the row the trader came from', async () => {
    panel(inbox([item(1), item(2, { subject: 'Evening scan' })]))

    await open(/Evening scan/)
    await userEvent.click(screen.getByRole('button', { name: 'All items' }))

    expect(screen.getByRole('button', { name: /Evening scan/ })).toHaveFocus()
  })
})

describe('accessibility', () => {
  const question = item(2, {
    kind: 'question',
    subject: 'Evening scan',
    card: {
      questions: [
        {
          header: 'Exit',
          question: 'Hold or exit?',
          multi_select: false,
          options: [{ label: 'Hold' }, { label: 'Exit' }],
        },
      ],
    },
  })
  const failed = item(3, { kind: 'failed', conversation_id: null, text: 'No API key.' })

  it('has no findings in the list, an order, a question and what failed', async () => {
    const { container } = render(
      <MemoryRouter>
        <InboxPanel
          inbox={inbox([item(1), question, failed])}
          bots={BOTS}
          onOpenChat={vi.fn()}
          onLeave={vi.fn()}
        />
      </MemoryRouter>
    )
    expect(await axe(container)).toHaveNoViolations()
    for (const subject of [/^Approve or reject/, /Evening scan/, /^Could not run/]) {
      await open(subject)
      expect(await axe(container)).toHaveNoViolations()
      await userEvent.click(screen.getByRole('button', { name: 'All items' }))
    }
  })
})

describe('InboxButton', () => {
  it('opens at the Inbox address, as the Charts page links it', async () => {
    listed.view = { rows: [item(1)], count: 1 }
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/agent/inbox']}>
          <InboxButton bots={BOTS} onOpenChat={vi.fn()} />
        </MemoryRouter>
      </QueryClientProvider>
    )

    const sheet = await screen.findByRole('dialog', { name: 'Inbox' })
    expect(await within(sheet).findByRole('button', { name: /Morning scan/ })).toBeInTheDocument()
  })
})
