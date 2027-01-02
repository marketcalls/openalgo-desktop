// Desktop-only: nothing of a new bot's proposal is saved until the trader saves
// it, each part as its card shows it, and once.

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SetupProposal } from '@/api/agentSetup'
import { axe } from '@/test/a11y-utils'
import { refusal } from '@/test/botFixtures'
import { VizBlock } from './VizBlock'

const RULES = 'Report NIFTY open interest.\n\n**Never** guess a number.'

const PROPOSAL: SetupProposal = {
  id: 'p-1',
  bot: 'Desk',
  has: ['account', 'market', 'memory'],
  reason: null,
  parts: {
    name: 'NIFTY desk',
    description: 'Watches NIFTY options',
    instructions: RULES,
    tools: ['market'],
    automation: {
      name: 'Close',
      task: 'Report NIFTY at the close.',
      when: 'Every weekday at 15:20',
      web_search: false,
    },
  },
  answers: {},
}

const server = vi.hoisted(() => ({
  kept: null as unknown,
  posted: [] as Record<string, unknown>[],
  refuse: null as string | null,
  down: false,
}))

vi.mock('@/api/client', () => ({
  webClient: {
    get: async (path: string) => {
      if (server.down) throw new Error('down')
      if (path === '/agent/api/conversations/5/setup') return { data: { data: server.kept } }
      const toolkits = [{ key: 'market', description: 'Quotes, depth and history' }]
      return { data: { data: [], builtin: null, toolkits } }
    },
    post: async (_path: string, body: Record<string, unknown>) => {
      server.posted.push(body)
      if (body.part === server.refuse) throw refusal('Desk has instructions already.', 409)
      const kept = server.kept as SetupProposal
      const answer = body.action === 'leave' ? 'left' : { saved: body.value }
      server.kept = { ...kept, answers: { ...kept.answers, [body.part as string]: answer } }
      return { data: { data: server.kept } }
    },
  },
}))

function show(proposal: SetupProposal = PROPOSAL) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const spec = { conversation: 5, proposal }
  return render(
    <QueryClientProvider client={client}>
      <VizBlock item={{ at: 0, kind: 'bot_setup', spec, title: 'Setup', source: '' }} />
    </QueryClientProvider>
  )
}

const part = (name: string) => screen.getByRole('region', { name })
const button = (name: string, label: string) =>
  within(part(name)).getByRole('button', { name: label })

/** The card, once it has read that it still waits. */
async function waits() {
  await waitFor(() => expect(button('Name', 'Save')).toBeEnabled())
}

beforeEach(() => {
  server.kept = PROPOSAL
  server.posted = []
  server.refuse = null
  server.down = false
})

describe('SetupProposalCard', () => {
  it('shows each part whole, as plain text, and saves nothing by itself', async () => {
    const { container } = show()
    await waits()

    expect(screen.getByRole('heading', { name: 'How Desk would set itself up' })).toBeVisible()
    expect(part('Instructions').querySelector('p')?.textContent).toBe(RULES)
    expect(part('Instructions').querySelector('strong')).toBeNull()
    const tools = part('Tools')
    const [keeps, goes] = within(tools).getAllByRole('list')
    expect(keeps).toHaveTextContent('Quotes, depth and history')
    expect(goes).toHaveTextContent('accountmemory')
    expect(part('First automation')).toHaveTextContent(
      'Every weekday at 15:20. It does not search the web. It is offered no orders.'
    )
    expect(server.posted).toEqual([])
    expect(await axe(container)).toHaveNoViolations()
  })

  it('saves the text on the card, as proposed or as the trader changed it', async () => {
    const user = userEvent.setup()
    show()
    await waits()

    await user.click(button('Instructions', 'Save'))
    await waitFor(() => expect(part('Instructions')).toHaveTextContent('Saved'))
    expect(within(part('Instructions')).queryByRole('button')).toBeNull()

    await user.click(button('Name', 'Change'))
    const name = within(part('Name')).getByRole('textbox', { name: 'Name' })
    await user.clear(name)
    expect(button('Name', 'Save')).toBeDisabled()
    await user.type(name, 'My desk')
    await user.click(button('Name', 'Save'))
    await waitFor(() => expect(part('Name')).toHaveTextContent('Saved'))
    expect(part('Name')).toHaveTextContent('My desk')

    expect(server.posted).toEqual([
      { proposal: 'p-1', part: 'instructions', action: 'save', value: RULES },
      { proposal: 'p-1', part: 'name', action: 'save', value: 'My desk' },
    ])
  })

  it('leaves a part out, and takes back what the trader was changing', async () => {
    const user = userEvent.setup()
    show()
    await waits()

    await user.click(button('What it does', 'Change'))
    await user.type(within(part('What it does')).getByRole('textbox'), ' and more')
    await user.click(button('What it does', 'Undo my changes'))
    expect(part('What it does').querySelector('p')?.textContent).toBe('Watches NIFTY options')

    await user.click(button('What it does', 'Leave out'))
    await waitFor(() => expect(part('What it does')).toHaveTextContent('Left out'))
    expect(server.posted).toEqual([{ proposal: 'p-1', part: 'description', action: 'leave' }])
  })

  it('offers only the tools the bot has, and words for when its automation runs', async () => {
    const user = userEvent.setup()
    show()
    await waits()

    await user.click(button('Tools', 'Change'))
    expect(within(part('Tools')).getAllByRole('checkbox')).toHaveLength(3)
    await user.click(within(part('Tools')).getByRole('checkbox', { name: 'memory' }))
    await user.click(button('Tools', 'Save'))

    await waitFor(() => expect(button('First automation', 'Change')).toBeEnabled())
    await user.click(button('First automation', 'Change'))
    const when = within(part('First automation')).getByRole('textbox', { name: /When it runs/ })
    await user.clear(when)
    await user.type(when, 'every weekday at 15:10')
    await user.click(button('First automation', 'Save'))

    await waitFor(() => expect(server.posted).toHaveLength(2))
    expect(server.posted[0].value).toEqual(['market', 'memory'])
    expect(server.posted[1].value).toEqual({
      ...PROPOSAL.parts.automation,
      when: 'every weekday at 15:10',
    })
  })

  it('saves all that waits in turn, stopping where the server refuses', async () => {
    const user = userEvent.setup()
    server.refuse = 'instructions'
    show()
    await waits()

    await user.click(screen.getByRole('button', { name: 'Save all 5 parts' }))

    expect(await within(part('Instructions')).findByRole('alert')).toHaveTextContent(
      'Desk has instructions already.'
    )
    expect(server.posted.map((body) => body.part)).toEqual(['name', 'description', 'instructions'])
    expect(part('Tools')).not.toHaveTextContent('Saved')
    expect(await screen.findByRole('button', { name: 'Save all 3 parts' })).toBeEnabled()
  })

  it('saves a part as the trader changed it, also with all the others', async () => {
    const user = userEvent.setup()
    show()
    await waits()

    await user.click(button('Name', 'Change'))
    await user.clear(screen.getByRole('textbox', { name: 'Name' }))
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Index desk')
    await user.click(screen.getByRole('button', { name: 'Save all 5 parts' }))

    await waitFor(() => expect(server.posted).toHaveLength(5))
    expect(server.posted.map((body) => body.value)).toEqual([
      'Index desk',
      ...Object.values(PROPOSAL.parts).slice(1),
    ])
  })

  it('says when text from outside may have asked for it', async () => {
    const reason = 'This chat has read a web page, which may have asked for this.'
    const { container } = show({ ...PROPOSAL, reason })
    expect(screen.getByText(`${reason} Read each part before you save it.`)).toBeVisible()
    await waits()
    expect(await axe(container)).toHaveNoViolations()
  })

  it('shows what was answered before, after a reload', async () => {
    server.kept = { ...PROPOSAL, answers: { name: 'left', description: { saved: 'Mine' } } }
    show()
    await waitFor(() => expect(part('What it does')).toHaveTextContent('Mine'))
    expect(part('Name')).toHaveTextContent('Left out')
  })

  it.each([
    [{ ...PROPOSAL, id: 'p-2' }, 'The bot has made a newer proposal in this chat'],
    [null, 'This proposal is no longer kept'],
  ])('saves nothing from a card that no longer waits', async (kept, said) => {
    server.kept = kept
    show()
    expect(await screen.findByText(new RegExp(said))).toBeVisible()
    expect(button('Name', 'Save')).toBeDisabled()
    expect(screen.queryByRole('button', { name: /^Save all/ })).toBeNull()
  })

  it('says it cannot tell what is saved, and reads again when asked', async () => {
    const user = userEvent.setup()
    server.down = true
    show()
    await screen.findByText('OpenAlgo could not read what is saved of this already.')
    expect(button('Name', 'Save')).toBeDisabled()
    server.down = false
    await user.click(screen.getByRole('button', { name: 'Try again' }))
    await waits()
  })

  it('draws nothing of a card it cannot show whole', () => {
    const parts = { ...PROPOSAL.parts, trading: true }
    const { container } = show({ ...PROPOSAL, parts } as SetupProposal)
    expect(container).toBeEmptyDOMElement()
  })
})
