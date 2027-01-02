import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import { fireEvent } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  type AgentModel,
  agentQueryKeys,
  type Bot,
  type BotChange,
  type BotRef,
  type BotValues,
  type BuiltinBot,
  type Conversation,
  type ListConversationsParams,
  listBots,
} from '@/api/agent'
import { botOf } from '@/lib/agent/builtinBot'
import type { PanelView } from '@/lib/agent/panelPages'
import { routine } from '@/test/automationFixtures'
import { builtinBot, ownBot, refusal } from '@/test/botFixtures'
import { modelOfThisAi } from '@/test/modelMenu'
import { render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import { BotSidePanel, type BotSidePanelProps } from './BotSidePanel'

const DESK = ownBot(7, {
  name: 'Options desk',
  description: 'Weekly options',
  instructions: 'Keep answers short.',
})

function modelRow(id: number, name: string, isDefault = false): AgentModel {
  return {
    id,
    display_name: name,
    provider_kind: 'openai',
    model_name: `openai/${name.toLowerCase().replace(' ', '-')}`,
    base_url: null,
    has_api_key: true,
    api_key_fingerprint: null,
    api_key_source: 'provider:openai',
    tools_unreliable: false,
    last_tested_at: null,
    last_test_ok: true,
    last_test_error: null,
    default_reasoning_effort: 'off',
    is_default: isDefault,
    enabled: true,
    created_at: '2026-12-01T00:00:00+00:00',
    updated_at: '2026-12-01T00:00:00+00:00',
    supports_reasoning: false,
    supports_vision: false,
  }
}

const TOOLKITS = [
  { key: 'market', description: 'Quotes, depth and history' },
  { key: 'options', description: 'Option chains and greeks' },
]

const server = vi.hoisted(() => ({
  bot: null as Bot | null,
  builtin: null as BuiltinBot | null,
  updated: [] as Array<[BotRef, BotValues]>,
  deleted: [] as number[],
  history: [] as BotChange[],
  refuse: false,
  models: [] as AgentModel[],
  started: 0,
  gate: null as Promise<void> | null,
  chats: [] as Conversation[],
  listed: [] as ListConversationsParams[],
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => server.models,
  listModelCatalog: async () => [],
  listBots: async () => ({
    bots: server.bot ? [server.bot] : [],
    builtin: server.builtin ?? builtinBot(),
    toolkits: TOOLKITS,
  }),
  listConversations: async (params: ListConversationsParams) => {
    server.listed.push(params)
    return server.chats
  },
  updateBot: async (ref: BotRef, values: BotValues) => {
    server.started += 1
    if (server.gate) await server.gate
    if (server.refuse) throw refusal('name is longer than 80 characters')
    server.updated.push([ref, values])
    if (ref === 'builtin') {
      server.builtin = { ...(server.builtin ?? builtinBot()), ...values }
      return server.builtin
    }
    server.bot = { ...(server.bot as Bot), ...values }
    return server.bot
  },
  getBotChanges: async () => server.history,
  deleteBot: async (id: number) => {
    server.deleted.push(id)
    return { status: 'success' }
  },
}))

vi.mock('@/api/agentSkills', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentSkills')>()),
  getSkillSwitches: async (owner: BotRef) => ({
    skills: ['OpenScript', 'Flow'].map((title) => ({
      name: title.toLowerCase(),
      title,
      description: `Writes ${title}.`,
      source: 'builtin',
      on: owner === 7 && title === 'Flow',
      tokens: 200,
      readable: true,
      surfaces: ['chat'],
      toolkits: [],
    })),
    base_tokens: 300,
    tokens_on: owner === 7 ? 500 : 0,
  }),
}))

vi.mock('@/api/agentRoutines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentRoutines')>()),
  listRoutines: async (bot: BotRef) =>
    bot === 7 ? [routine(1), routine(2, { enabled: false }), routine(4)] : [],
}))

vi.mock('@/api/agentCommands', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentCommands')>()),
  getCommandSettings: async (owner: BotRef) => ({
    approval_level: owner === 7 ? 'full' : 'ask',
    approval_label: owner === 7 ? 'Full access' : 'Ask for approval',
    orders_kept: 'Orders keep their own approval at every level.',
    levels: [
      { level: 'ask', label: 'Ask for approval', approval_hint: 'Asks you first.' },
      { level: 'full', label: 'Full access', approval_hint: 'Saves run without a card.' },
    ],
  }),
}))

vi.mock('@/api/agentJournal', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentJournal')>()),
  getBotJournal: async () => ({
    day: '2026-12-04',
    previous: '2026-12-03',
    next: null,
    calls: [],
    more_calls: false,
    replies: [
      {
        id: 1,
        at: '2026-12-04T04:00:00+00:00',
        conversation_id: 12,
        chat: 'Morning plan',
        text: 'Bought 50.',
        tools: [],
      },
    ],
    more_replies: false,
    spend: [],
  }),
}))

vi.mock('@/api/agentMcp', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentMcp')>()),
  getMcpConnectors: async () => ({ enabled: true, servers: [], max_custom: 10 }),
}))

beforeEach(() => {
  server.bot = { ...DESK }
  server.builtin = null
  server.updated = []
  server.deleted = []
  server.history = []
  server.refuse = false
  server.models = [modelRow(1, 'House model', true)]
  server.started = 0
  server.gate = null
  server.chats = []
  server.listed = []
})

type Handlers = Pick<
  BotSidePanelProps,
  'onClose' | 'onOpenMemory' | 'onSelectChat' | 'onNewChat' | 'onDeleted'
>

/** The panel as the chat page mounts it: the bot comes from the shared listing. */
function Mounted({ botId, ...props }: Partial<BotSidePanelProps> & { botId: number | null }) {
  const listing = useQuery({ queryKey: agentQueryKeys.bots(), queryFn: listBots })
  const [view, setView] = useState<PanelView>({ tab: 'details', pages: [] })
  const bot = botOf(listing.data, botId)
  if (!listing.data || bot === null) return null
  const handlers: Handlers = {
    onClose: vi.fn(),
    onOpenMemory: vi.fn(),
    onSelectChat: vi.fn(),
    onNewChat: vi.fn(),
    onDeleted: vi.fn(),
  }
  return (
    <BotSidePanel
      bot={bot}
      builtinName="OpenAlgo"
      toolkits={listing.data.toolkits}
      surface={['chat']}
      activeId={null}
      running={false}
      state="idle"
      view={view}
      onViewChange={setView}
      {...handlers}
      {...props}
    />
  )
}

function renderPanel(props: Partial<BotSidePanelProps> & { botId?: number | null } = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const handlers: Handlers = {
    onClose: vi.fn(),
    onOpenMemory: vi.fn(),
    onSelectChat: vi.fn(),
    onNewChat: vi.fn(),
    onDeleted: vi.fn(),
  }
  render(
    <QueryClientProvider client={client}>
      <Mounted botId={DESK.id} {...handlers} {...props} />
    </QueryClientProvider>
  )
  return { client, handlers }
}

/** A screen as narrow as a phone's or not; motion is reduced so a close is immediate. */
function screenIs(phone: boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    value: (query: string) => ({
      matches: query.includes('max-width') ? phone : true,
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }),
  })
}

const realMatchMedia = window.matchMedia
afterEach(() => {
  Object.defineProperty(window, 'matchMedia', { configurable: true, value: realMatchMedia })
})

describe('BotSidePanel', () => {
  it('opens what the bot remembers, the built-in one under its own name', async () => {
    const user = userEvent.setup()
    const { handlers } = renderPanel({ botId: null })

    await user.click(await screen.findByRole('button', { name: /^Memory/ }))

    expect(handlers.onOpenMemory).toHaveBeenCalledWith(
      expect.objectContaining({ id: null, name: 'OpenAlgo' })
    )
  })

  it("says how many of the bot's automations are on, and opens its page of them", async () => {
    const user = userEvent.setup()
    renderPanel()

    const row = await screen.findByRole('button', { name: /^Automations.*2 on/ })
    await user.click(row)

    expect(window.location.pathname).toBe('/agent/automations/7')
  })

  it.each([
    [true, 1],
    [false, 0],
  ])(
    'opening a chat closes the panel only where it covers the chat (phone %s)',
    async (phone, closes) => {
      screenIs(phone)
      server.chats = [
        {
          id: 12,
          user_id: 'trader',
          title: 'Morning plan',
          surface: 'chat',
          agno_session_id: null,
          bot_id: 7,
          created_at: '2026-12-04T09:00:00+00:00',
          updated_at: '2026-12-04T09:05:00+00:00',
        },
      ]
      const user = userEvent.setup()
      const { handlers } = renderPanel()

      await user.click(await screen.findByRole('button', { name: /^Morning plan/ }))

      expect(server.listed).toEqual([{ surface: ['chat'], bot_id: 7 }])
      expect(handlers.onSelectChat).toHaveBeenCalledWith(12)
      expect(handlers.onClose).toHaveBeenCalledTimes(closes)

      await user.click(screen.getByRole('button', { name: 'New chat' }))
      expect(handlers.onNewChat).toHaveBeenCalledWith(7)
    }
  )

  it.each([
    [true, 1],
    [false, 0],
  ])(
    'opening a chat from the journal closes the panel only where it covers the chat (phone %s)',
    async (phone, closes) => {
      screenIs(phone)
      const user = userEvent.setup()
      const { handlers } = renderPanel()

      await user.click(await screen.findByRole('tab', { name: 'Journal' }))
      await user.click(await screen.findByRole('link', { name: 'Morning plan' }))

      expect(handlers.onClose).toHaveBeenCalledTimes(closes)
    }
  )

  it('shows the journal on its tab, and the arrow keys move between the tabs', async () => {
    const user = userEvent.setup()
    renderPanel()

    const details = await screen.findByRole('tab', { name: 'Details' })
    expect(details).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tabpanel')).toHaveAccessibleName('Details')

    await user.click(screen.getByRole('tab', { name: 'Journal' }))
    expect(await screen.findByText('No orders or other changes.')).toBeInTheDocument()
    expect(screen.getByRole('tabpanel')).toHaveAccessibleName('Journal')
    expect(screen.queryByRole('button', { name: 'Name: Options desk. Edit' })).toBeInTheDocument()

    await user.keyboard('{ArrowLeft}')
    expect(screen.getByRole('tab', { name: 'Details' })).toHaveFocus()
    expect(screen.getByRole('tab', { name: 'Details' })).toHaveAttribute('aria-selected', 'true')
  })

  it('renames the bot in place: Enter saves, Escape keeps the old name', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Name: Options desk. Edit' }))
    await user.clear(screen.getByRole('textbox', { name: 'Name' }))
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Scout{Escape}')
    expect(server.updated).toEqual([])
    expect(screen.getByRole('button', { name: 'Name: Options desk. Edit' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Name: Options desk. Edit' }))
    await user.clear(screen.getByRole('textbox', { name: 'Name' }))
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Scout{Enter}')
    expect(await screen.findByRole('button', { name: 'Name: Scout. Edit' })).toBeInTheDocument()
    expect(server.updated).toEqual([[7, { name: 'Scout' }]])
  })

  it('never saves an empty name', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Name: Options desk. Edit' }))
    await user.clear(screen.getByRole('textbox', { name: 'Name' }))
    await user.keyboard('{Enter}')
    expect(server.updated).toEqual([])
  })

  it('saves a shape as soon as it is picked, and draws the bot in it', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Edit avatar' }))
    const editor = screen.getByRole('dialog', { name: 'Edit avatar' })
    const shapes = within(editor).getByRole('group', { name: 'Shape' })
    expect(within(shapes).getAllByRole('button')).toHaveLength(13)
    expect(within(shapes).getByRole('button', { name: 'Candle shape' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
    await user.click(within(shapes).getByRole('button', { name: 'Star shape' }))

    await waitFor(() => expect(server.updated).toEqual([[7, { shape: 'star' }]]))
    expect(within(shapes).getByRole('button', { name: 'Star shape' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
    const avatar = screen.getByRole('button', { name: 'Edit avatar' })
    expect(avatar.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'star')
  })

  it('saves a colour and a face ink as soon as they are picked', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Edit avatar' }))
    const editor = screen.getByRole('dialog', { name: 'Edit avatar' })
    expect(within(editor).getByRole('button', { name: 'Use blue' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
    await user.click(within(editor).getByRole('button', { name: 'Use teal' }))
    await user.click(within(editor).getByRole('button', { name: 'White' }))

    await waitFor(() =>
      expect(server.updated).toEqual([
        [7, { color: 'teal' }],
        [7, { face_color: 'white' }],
      ])
    )
    expect(within(editor).getByRole('button', { name: 'Use teal' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
  })

  it('puts the old value back and says so when a save is refused', async () => {
    server.refuse = true
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('switch', { name: 'May place orders' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('name is longer than 80 characters')
    expect(screen.getByRole('switch', { name: 'May place orders' })).not.toBeChecked()
  })

  it("sets the bot's reasoning from its menu, and holds it while a turn runs", async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: "Reasoning Model's own. Change" }))
    await user.click(screen.getByRole('menuitemradio', { name: /High/ }))
    await waitFor(() => expect(server.updated).toEqual([[7, { reasoning_effort: 'high' }]]))
  })

  it('locks the model and reasoning while one of its turns runs', async () => {
    renderPanel({ running: true })

    expect(
      await screen.findByRole('button', { name: "Reasoning Model's own. Change" })
    ).toBeDisabled()
    expect(await screen.findByRole('button', { name: /^Model House model/ })).toBeDisabled()
  })

  it('sends a second change to the same bot only after the first is saved', async () => {
    let release = () => {}
    server.gate = new Promise<void>((resolve) => {
      release = resolve
    })
    const user = userEvent.setup()
    renderPanel()

    const trading = await screen.findByRole('switch', { name: 'May place orders' })
    await user.click(trading)
    await user.click(trading)
    await waitFor(() => expect(server.started).toBe(1))
    expect(trading).not.toBeChecked()

    release()
    await waitFor(() =>
      expect(server.updated).toEqual([
        [7, { may_trade: true }],
        [7, { may_trade: false }],
      ])
    )
    expect(server.bot?.may_trade).toBe(false)
  })

  it('says why a save on a settings page was refused, on that page', async () => {
    server.refuse = true
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: /Tools/ }))
    await user.click(screen.getByRole('checkbox', { name: 'All tools' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('name is longer than 80 characters')
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('switches trading on and the sandbox on, each on its own', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('switch', { name: 'May place orders' }))
    await user.click(screen.getByRole('switch', { name: 'Trade in the sandbox' }))

    await waitFor(() =>
      expect(server.updated).toEqual([
        [7, { may_trade: true }],
        [7, { paper: true }],
      ])
    )
  })

  it('starts a chosen tool list from every tool, and saves what is left ticked', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: /Tools/ }))
    await user.click(screen.getByRole('checkbox', { name: 'All tools' }))
    await waitFor(() => expect(server.updated).toEqual([[7, { toolkits: ['market', 'options'] }]]))

    await user.click(await screen.findByRole('checkbox', { name: 'Option chains and greeks' }))
    await waitFor(() => expect(server.updated.at(-1)).toEqual([7, { toolkits: ['market'] }]))
  })

  it('saves instructions only when asked, and Escape walks back a page', async () => {
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: /Instructions/ }))
    const field = screen.getByRole('textbox', { name: 'Instructions' })
    await user.clear(field)
    await user.type(field, 'Only NIFTY.')
    expect(server.updated).toEqual([])
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(server.updated).toEqual([[7, { instructions: 'Only NIFTY.' }]]))

    await user.click(field)
    await user.keyboard('{Escape}')
    expect(screen.getByRole('button', { name: 'Edit avatar' })).toBeInTheDocument()
  })

  it('puts earlier instructions from the history on the instructions page, to save', async () => {
    server.history = [
      {
        id: 3,
        at: '2026-12-06T09:00:00Z',
        actor: 'person',
        field: 'instructions',
        summary: 'Instructions: 12 to 19 characters',
        before: 'Watch BANKNIFTY.',
        after: 'Keep answers short.',
        restorable: true,
      },
    ]
    const user = userEvent.setup()
    renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Settings' }))
    await user.click(screen.getByRole('button', { name: /History/ }))
    await user.click(await screen.findByRole('button', { name: 'Earlier version' }))
    await user.click(screen.getByRole('button', { name: 'Put back in the editor' }))

    expect(screen.getByRole('textbox', { name: 'Instructions' })).toHaveValue('Watch BANKNIFTY.')
    expect(server.updated).toEqual([])
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(server.updated).toEqual([[7, { instructions: 'Watch BANKNIFTY.' }]]))
    expect(screen.getByRole('textbox', { name: 'Instructions' })).toHaveValue('Watch BANKNIFTY.')
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
  })

  it('asks before deleting a bot, and says its chats stay under the built-in bot', async () => {
    const user = userEvent.setup()
    const { handlers } = renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Settings' }))
    await user.click(screen.getByRole('button', { name: 'Delete Options desk' }))
    const confirm = screen.getByRole('dialog', { name: 'Delete Options desk?' })
    expect(confirm).toHaveTextContent('Its chats stay, under OpenAlgo.')
    expect(confirm).toHaveTextContent(
      'An order that waits for your approval in them is not placed.'
    )
    expect(server.deleted).toEqual([])

    await user.click(within(confirm).getByRole('button', { name: 'Delete' }))
    await waitFor(() => expect(handlers.onDeleted).toHaveBeenCalledWith(7))
    expect(server.deleted).toEqual([7])
  })

  it('draws the built-in bot as the green hexagon', async () => {
    renderPanel({ botId: null })

    const avatar = await screen.findByRole('button', { name: 'Edit avatar' })
    expect(avatar.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'hexagon')
    expect(screen.getByRole('button', { name: /^Job: Every chat without a bot/ })).toBeVisible()
  })

  it('says how many skills this bot has on and opens the switches', async () => {
    const user = userEvent.setup()
    renderPanel()

    const row = await screen.findByRole('button', { name: /^Skills/ })
    await waitFor(() => expect(row).toHaveTextContent('1 on'))
    await user.click(row)

    expect(await screen.findByRole('switch', { name: 'Flow skill' })).toBeChecked()
    expect(screen.getByRole('switch', { name: 'OpenScript skill' })).not.toBeChecked()
  })

  it("shows the built-in bot's own skills, none on", async () => {
    renderPanel({ botId: null })

    const row = await screen.findByRole('button', { name: /^Skills/ })
    await waitFor(() => expect(row).toHaveTextContent('None on'))
  })

  it("shows this bot's approval level and opens its page", async () => {
    const user = userEvent.setup()
    renderPanel()

    const row = await screen.findByRole('button', { name: /^Approval level/ })
    await waitFor(() => expect(row).toHaveTextContent('Full access'))
    await user.click(row)

    expect(await screen.findByRole('radio', { name: 'Full access' })).toBeChecked()
    expect(screen.getByText('Orders keep their own approval at every level.')).toBeVisible()
  })

  it('shows no row for what the desktop does not have', async () => {
    renderPanel({ botId: null })

    await screen.findByRole('switch', { name: 'May place orders' })
    expect(screen.queryByText('Commands')).toBeNull()
  })

  it('edits every field of the built-in bot as it does another bot', async () => {
    const user = userEvent.setup()
    renderPanel({ botId: null })

    await user.click(await screen.findByRole('button', { name: 'Name: OpenAlgo. Edit' }))
    await user.clear(screen.getByRole('textbox', { name: 'Name' }))
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'Desk{Enter}')
    await user.click(screen.getByRole('button', { name: /^Job: / }))
    await user.type(screen.getByRole('textbox', { name: 'Job' }), 'Watches NIFTY{Enter}')
    await user.click(screen.getByRole('switch', { name: 'May place orders' }))
    await user.click(screen.getByRole('switch', { name: 'Trade in the sandbox' }))
    await user.click(screen.getByRole('button', { name: /Tools/ }))
    await user.click(screen.getByRole('checkbox', { name: 'All tools' }))

    await waitFor(() =>
      expect(server.updated).toEqual([
        ['builtin', { name: 'Desk' }],
        ['builtin', { description: 'Watches NIFTY' }],
        ['builtin', { may_trade: false }],
        ['builtin', { paper: true }],
        ['builtin', { toolkits: ['market', 'options'] }],
      ])
    )
  })

  it("picks the built-in bot's own model or the default, and says which it runs on", async () => {
    server.models = [modelRow(1, 'House model', true), modelRow(2, 'Fast model')]
    const user = userEvent.setup()
    renderPanel({ botId: null })

    const picker = await screen.findByRole('button', { name: /^Model House model/ })
    expect(picker).toHaveTextContent('(default)')
    expect(picker).toHaveAttribute('title', 'Follows the default model set in Agent settings')
    await user.click(picker)
    await user.click(await modelOfThisAi(/Fast model/))
    await waitFor(() => expect(server.updated).toEqual([['builtin', { model_id: 2 }]]))

    await user.click(await screen.findByRole('button', { name: 'Model Fast model. Change it.' }))
    await user.click(screen.getByRole('menuitemradio', { name: /Use the default model/ }))
    await waitFor(() => expect(server.updated.at(-1)).toEqual(['builtin', { model_id: null }]))
  })

  it('resets the built-in bot to the green hexagon, and another bot to its own default', async () => {
    server.builtin = builtinBot({ color: 'purple', face_color: 'white', shape: 'star' })
    const user = userEvent.setup()
    renderPanel({ botId: null })

    await user.click(await screen.findByRole('button', { name: 'Edit avatar' }))
    await user.click(screen.getByRole('button', { name: 'Reset' }))

    await waitFor(() =>
      expect(server.updated).toEqual([
        ['builtin', { color: 'green', face_color: null, shape: 'hexagon' }],
      ])
    )
    const avatar = screen.getByRole('button', { name: 'Edit avatar' })
    await waitFor(() =>
      expect(avatar.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'hexagon')
    )
  })

  it('opens the built-in bot settings with its instructions and history, and no delete', async () => {
    const user = userEvent.setup()
    renderPanel({ botId: null })

    await user.click(await screen.findByRole('button', { name: 'Settings' }))

    expect(screen.getByRole('button', { name: /Instructions/ })).toBeVisible()
    expect(screen.getByRole('button', { name: /History/ })).toBeVisible()
    expect(screen.queryByRole('button', { name: /^Delete/ })).toBeNull()
    expect(screen.getByText(/cannot be archived or deleted/)).toBeVisible()
  })

  it('closes once its leaving slide has played', async () => {
    const user = userEvent.setup()
    const { handlers } = renderPanel()

    await user.click(await screen.findByRole('button', { name: 'Close' }))
    const panel = screen.getByRole('complementary', { name: 'Options desk' })
    expect(panel).toHaveAttribute('data-leaving')
    expect(handlers.onClose).not.toHaveBeenCalled()

    fireEvent.animationEnd(panel)
    expect(handlers.onClose).toHaveBeenCalledTimes(1)
  })
})
