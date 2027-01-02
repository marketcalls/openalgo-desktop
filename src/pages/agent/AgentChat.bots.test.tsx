/**
 * The chat page with bots: a new chat follows its bot's model and is sent with
 * the bot, an open chat keeps its own model on the server, and the open chat is
 * in the address so a link or a reload opens it again.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  AgentModel,
  Bot,
  BotRef,
  BotValues,
  ChatMessage,
  Conversation,
  ListConversationsParams,
} from '@/api/agent'
import type { VoiceButtonProps } from '@/components/agent/VoiceButton'
import { SETUP_JOBS } from '@/lib/agent/setup'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import { builtinBot, ownBot, refusal } from '@/test/botFixtures'
import { modelOfThisAi } from '@/test/modelMenu'
import AgentChat from './AgentChat'

function modelRow(id: number, name: string, isDefault = false): AgentModel {
  return {
    id,
    provider_kind: 'openai',
    model_name: name.toLowerCase().replaceAll(' ', '-'),
    display_name: name,
    base_url: null,
    enabled: true,
    is_default: isDefault,
    supports_reasoning: false,
    default_reasoning_effort: 'off',
    supports_vision: false,
    tools_unreliable: false,
    last_tested_at: null,
    last_test_ok: true,
    last_test_error: null,
    has_api_key: true,
    api_key_fingerprint: null,
    api_key_source: 'provider:openai',
    created_at: '2026-12-01T00:00:00+00:00',
    updated_at: '2026-12-01T00:00:00+00:00',
  }
}

const sol = modelRow(1, 'GPT-6.1 Sol', true)
const mini = modelRow(3, 'GPT-6.1 Mini')
const models: AgentModel[] = [sol, mini]

const DESK: Bot = ownBot(7, {
  name: 'Options desk',
  instructions: 'Answer only about NIFTY options.',
  color: 'amber',
  model_id: mini.id,
})

function chat(id: number, title: string, botId: number | null, modelId: number | null) {
  return {
    id,
    user_id: 'trader',
    title,
    surface: 'chat',
    agno_session_id: null,
    bot_id: botId,
    model_id: modelId,
    created_at: '2026-12-04T09:00:00+00:00',
    updated_at: '2026-12-04T09:05:00+00:00',
  } satisfies Conversation
}

const builtinChat = chat(41, 'Nifty outlook', null, null)
const deskChat = chat(42, 'Weekly straddle', DESK.id, sol.id)
const answeringChat: Conversation = { ...chat(43, 'Live straddle', null, null), running: true }
const stored: Record<number, Conversation> = { 41: builtinChat, 42: deskChat, 43: answeringChat }

function turns(id: number): ChatMessage[] {
  const all: ChatMessage[] = [
    {
      id: id * 10,
      conversation_id: id,
      role: 'user',
      content: `Question in chat ${id}`,
      tools: [],
      notices: [],
      created_at: '2026-12-04T09:00:00+00:00',
    },
    {
      id: id * 10 + 1,
      conversation_id: id,
      role: 'assistant',
      content: `Answer in chat ${id}`,
      tools: [],
      notices: [],
      created_at: '2026-12-04T09:00:05+00:00',
    },
  ]
  return stored[id]?.running ? all.slice(0, 1) : all
}

const api = vi.hoisted(() => ({
  opened: [] as number[],
  moved: [] as Array<[number, number | null]>,
  sent: [] as Record<string, unknown>[],
  paths: [] as string[],
  replies: [] as AgentFrame[],
  /** Holds a stream open once its frames are out. */
  open: null as Promise<void> | null,
  bots: [] as Bot[],
  created: [] as BotValues[],
  refuseCreate: null as string | null,
  deleted: [] as number[],
  spoken: [] as unknown[],
}))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async (request: AgentStreamRequest) => {
    api.sent.push(request.body as Record<string, unknown>)
    api.paths.push(request.path)
    for (const frame of api.replies) request.onFrame(frame)
    await api.open
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => models,
  listModelCatalog: async () => [],
  getSettings: async () => ({ data: { trading_enabled: false } }),
  getVoiceConfig: async () => ({ data: {} }),
  listBots: async () => ({ bots: api.bots, builtin: builtinBot(), toolkits: [] }),
  createBot: async (values: BotValues) => {
    if (api.refuseCreate) throw refusal(api.refuseCreate)
    api.created.push(values)
    const created = { ...DESK, ...values, id: 8, instructions: null, model_id: null }
    api.bots = [...api.bots, created]
    return created
  },
  updateBot: async (id: number, values: BotValues) => {
    api.bots = api.bots.map((bot) => (bot.id === id ? { ...bot, ...values } : bot))
    return api.bots.find((bot) => bot.id === id)
  },
  deleteBot: async (id: number) => {
    api.deleted.push(id)
    api.bots = api.bots.filter((bot) => bot.id !== id)
    return { status: 'success' }
  },
  getBotMemory: async (owner: BotRef) => ({
    notes: `kept by ${owner}`,
    revision: 1,
    lines: 1,
    bytes: 9,
    archived: 0,
    forgotten: [],
    max_lines: 200,
    max_bytes: 24000,
  }),
  getBotMemoryChanges: async () => [],
  listConversations: async (params?: ListConversationsParams) =>
    params?.bot_id === DESK.id ? [deskChat] : [builtinChat],
  getConversation: async (id: number) => {
    api.opened.push(id)
    const row = stored[id]
    if (!row) throw refusal('Conversation not found', 404)
    return { conversation: row, messages: turns(id), openRequests: [] }
  },
  recordVoiceTranscript: async (...line: unknown[]) => {
    api.spoken.push(line)
    return { conversation_id: 60 }
  },
  setConversationModel: async (id: number, modelId: number | null) => {
    api.moved.push([id, modelId])
    return { ...stored[id], model_id: modelId }
  },
}))

vi.mock('@/api/agentCommands', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentCommands')>()),
  getChatCommandLevel: async (id: number) => ({
    level: id === deskChat.id ? 'full' : null,
    label: id === deskChat.id ? 'Full access' : 'Ask for approval',
    bot_level: 'ask',
    bot_label: 'Ask for approval',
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
        conversation_id: deskChat.id,
        chat: deskChat.title,
        text: 'The straddle is up 4 percent.',
        tools: [],
      },
    ],
    more_replies: false,
    spend: [],
  }),
}))

vi.mock('@/components/agent/VoiceButton', () => ({
  VoiceButton: ({ onSpokenLine }: VoiceButtonProps) => (
    <button type="button" onClick={() => onSpokenLine?.('trader', 'Where is NIFTY?')}>
      Say a line
    </button>
  ),
}))

beforeEach(() => {
  api.opened.length = 0
  api.moved.length = 0
  api.sent.length = 0
  api.paths.length = 0
  api.replies = []
  api.open = null
  api.bots = [DESK]
  api.created = []
  api.refuseCreate = null
  api.deleted = []
  api.spoken = []
})

function Address() {
  const location = useLocation()
  return <output aria-label="Address">{`${location.pathname}${location.search}`}</output>
}

function renderAt(path: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/agent" element={<AgentChat />} />
          <Route path="/agent/c/:conversationId" element={<AgentChat />} />
        </Routes>
        <Address />
      </MemoryRouter>
    </QueryClientProvider>
  )
}

const address = () => screen.getByRole('status', { name: 'Address' })
const heading = () => screen.getByRole('heading', { level: 1 })
const headerBot = async (name: string) =>
  within(await screen.findByRole('heading', { level: 1, name })).getByRole('button')

describe('AgentChat with an answer still running', () => {
  it('follows the answer a chat opened by its address is still writing', async () => {
    api.replies = [
      {
        type: 'start',
        run_id: 'run-43',
        session_id: 'session-43',
        conversation_id: 43,
        user_message_id: 430,
      },
      { type: 'token', delta: 'Still pricing the legs.' },
    ]
    renderAt('/agent/c/43')

    expect(await screen.findByText('Still pricing the legs.')).toBeInTheDocument()
    expect(screen.getByText('Question in chat 43')).toBeInTheDocument()
    expect(api.paths).toEqual(['/conversations/43/live'])
    expect(api.sent).toEqual([{ after: 0 }])
  })

  it('reads the chat again when its answer ended before the page could follow it', async () => {
    renderAt('/agent/c/43')

    await waitFor(() => expect(api.opened).toEqual([43, 43]))
    expect(api.paths).toEqual(['/conversations/43/live'])
  })
})

describe('AgentChat with bots', () => {
  it("starts a bot's chat on the bot's model, sends the bot, and takes the new id into the address", async () => {
    api.replies = [
      { type: 'start', run_id: 'run-1', session_id: 'session-1', conversation_id: 50 },
      { type: 'token', delta: 'Straddle premium is rich.' },
      { type: 'done', reason: 'stop' },
    ]
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await waitFor(() => expect(heading()).toHaveTextContent('Options desk'))
    const trigger = await screen.findByRole('button', { name: /^Model GPT-6\.1 Mini/ })
    expect(trigger).toHaveAttribute('title', "Uses Options desk's model")

    await user.type(screen.getByLabelText('Message the agent'), 'Price the straddle{Enter}')

    expect(await screen.findByText('Straddle premium is rich.')).toBeInTheDocument()
    expect(api.sent[0]).toMatchObject({ bot_id: DESK.id, surface: 'chat' })
    expect(api.sent[0]).not.toHaveProperty('model_id')
    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/50'))
    // The chat on screen is the one the address now names: nothing reloads it.
    expect(api.opened).toEqual([])
    expect(screen.getByText('Straddle premium is rich.')).toBeInTheDocument()
  })

  it('shows the bot that answers under its answer', async () => {
    let end = () => {}
    api.open = new Promise((resolve) => {
      end = resolve
    })
    api.bots = [{ ...DESK, shape: 'star' }]
    const user = userEvent.setup()
    renderAt('/agent?bot=7')
    await waitFor(() => expect(heading()).toHaveTextContent('Options desk'))

    await user.type(screen.getByLabelText('Message the agent'), 'Price the straddle{Enter}')

    const line = await screen.findByTestId('turn-status')
    expect(line.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'star')
    await act(async () => end())
  })

  it('sends a model picked for a new chat with its first message', async () => {
    api.replies = [{ type: 'done', reason: 'stop' }]
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await user.click(await screen.findByRole('button', { name: /^Model GPT-6\.1 Mini/ }))
    await user.click(await modelOfThisAi(/^GPT-6\.1 Sol/))
    await user.type(screen.getByLabelText('Message the agent'), 'hello{Enter}')

    await waitFor(() => expect(api.sent).toHaveLength(1))
    expect(api.sent[0]).toMatchObject({ bot_id: DESK.id, model_id: sol.id })
    expect(api.moved).toEqual([])
  })

  it('records a spoken line in a chat of the bot on screen', async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await user.click(await screen.findByRole('button', { name: 'Say a line' }))

    await waitFor(() => expect(api.spoken).toEqual([['trader', 'Where is NIFTY?', null, DESK.id]]))
  })

  it("says on a waiting order that the bot's orders go to the sandbox now", async () => {
    api.bots = [{ ...DESK, paper: true }]
    api.replies = [
      { type: 'start', run_id: 'run-1', session_id: 'session-1', conversation_id: 50 },
      {
        type: 'confirm',
        run_id: 'run-1',
        session_id: 'session-1',
        level: 'Full access',
        requirements: [
          {
            id: 'req-1',
            tool_call_id: 'call-1',
            tool_name: 'cancel_all_orders',
            args: {},
            missing: [],
            kind: 'confirmation',
          },
        ],
      },
    ]
    const user = userEvent.setup()
    renderAt('/agent?bot=7')
    await headerBot('Options desk')
    await user.type(screen.getByLabelText('Message the agent'), 'cancel them{Enter}')

    expect(await screen.findByText(/^This bot trades in the sandbox\./)).toBeInTheDocument()
    expect(screen.getByText('Approval level: Full access')).toBeInTheDocument()
  })

  it('opens a chat from a link with its bot and its own model', async () => {
    renderAt('/agent/c/42')

    expect(await screen.findByText('Answer in chat 42')).toBeInTheDocument()
    expect(api.opened).toEqual([42])
    expect(heading()).toHaveTextContent('Options desk')
    const trigger = await screen.findByRole('button', { name: /^Model GPT-6\.1 Sol/ })
    expect(trigger).toHaveAttribute('title', "This chat's own model")
  })

  it("shows the open chat's approval level beside its model, and none before there is a chat", async () => {
    renderAt('/agent/c/42')
    expect(
      await screen.findByRole('button', {
        name: 'Approval level in this chat: Full access. Change',
      })
    ).toBeVisible()

    await userEvent.setup().click(screen.getByRole('button', { name: 'New chat' }))
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /^Approval level in this chat/ })).toBeNull()
    )
  })

  it("keeps an open chat's model on the chat, and following the bot again clears it", async () => {
    const user = userEvent.setup()
    renderAt('/agent/c/42')
    await screen.findByText('Answer in chat 42')

    await user.click(await screen.findByRole('button', { name: /^Model GPT-6\.1 Sol/ }))
    await user.click(
      await screen.findByRole('menuitemradio', { name: /^Use Options desk's model/ })
    )

    await waitFor(() => expect(api.moved).toEqual([[42, null]]))
    const following = await screen.findByRole('button', { name: /^Model GPT-6\.1 Mini/ })
    expect(following).toHaveAttribute('title', "Uses Options desk's model")

    await user.click(following)
    await user.click(await modelOfThisAi(/^GPT-6\.1 Sol/))
    await waitFor(() =>
      expect(api.moved).toEqual([
        [42, null],
        [42, sol.id],
      ])
    )
  })

  it('puts a chat opened from the list in the address, and a new chat takes it out', async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: /^Nifty outlook/ }))
    expect(await screen.findByText('Answer in chat 41')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/41'))
    expect(api.opened).toEqual([41])

    await user.click(screen.getByRole('button', { name: 'New chat with Options desk' }))

    await waitFor(() => expect(address()).toHaveTextContent('/agent?bot=7'))
    expect(screen.queryByText('Answer in chat 41')).toBeNull()
    expect(heading()).toHaveTextContent('Options desk')
  })

  it('creates a bot on a free name and colour in one click, and opens its chat and its panel', async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: 'New bot' }))
    const dialog = await screen.findByRole('dialog', { name: 'Create a new bot' })
    expect(within(dialog).getByRole('textbox', { name: 'Name' })).toHaveAttribute(
      'placeholder',
      'Scout'
    )
    expect(within(dialog).getByRole('button', { name: 'Candle shape' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
    expect(within(dialog).getByRole('button', { name: 'Use green' })).toHaveAttribute(
      'aria-pressed',
      'true'
    )
    await user.click(within(dialog).getByRole('button', { name: 'Create' }))

    await waitFor(() => expect(address()).toHaveTextContent('/agent?bot=8'))
    expect(api.created).toEqual([{ name: 'Scout', color: 'green', shape: 'candle' }])
    expect(heading()).toHaveTextContent('Scout')
    expect(screen.getByRole('complementary', { name: 'Scout' })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Create a new bot' })).toBeNull()
  })

  it('creates a bot with the name, shape and colour picked in the dialog', async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: 'New bot' }))
    const dialog = await screen.findByRole('dialog', { name: 'Create a new bot' })
    await user.type(within(dialog).getByRole('textbox', { name: 'Name' }), '  Nifty watcher ')
    await user.click(within(dialog).getByRole('button', { name: 'Ghost shape' }))
    await user.click(within(dialog).getByRole('button', { name: 'Use purple' }))
    expect(within(dialog).getByRole('img', { name: 'Nifty watcher' })).toHaveAttribute(
      'data-mascot-shape',
      'ghost'
    )
    await user.click(within(dialog).getByRole('button', { name: 'Create' }))

    await waitFor(() =>
      expect(api.created).toEqual([{ name: 'Nifty watcher', color: 'purple', shape: 'ghost' }])
    )
  })

  it('says inside the dialog why a bot could not be made, keeping what was picked', async () => {
    api.refuseCreate = 'A user may have at most 50 bots'
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: 'New bot' }))
    const dialog = await screen.findByRole('dialog', { name: 'Create a new bot' })
    await user.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'Nifty watcher')
    await user.click(within(dialog).getByRole('button', { name: 'Create' }))

    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'A user may have at most 50 bots'
    )
    expect(within(dialog).getByRole('textbox', { name: 'Name' })).toHaveValue('Nifty watcher')
    api.refuseCreate = null
    await user.click(within(dialog).getByRole('button', { name: 'Create' }))
    await waitFor(() =>
      expect(api.created).toEqual([expect.objectContaining({ name: 'Nifty watcher' })])
    )
  })

  it('makes nothing when the dialog is cancelled', async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: 'New bot' }))
    const dialog = await screen.findByRole('dialog', { name: 'Create a new bot' })
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }))

    expect(screen.queryByRole('dialog', { name: 'Create a new bot' })).toBeNull()
    expect(api.created).toEqual([])
  })

  it('deletes a bot from its sidebar menu after asking, and its open chat goes to the built-in bot', async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await user.click(await headerBot('Options desk'))
    expect(screen.getByRole('complementary', { name: 'Options desk' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Delete' }))
    const confirm = await screen.findByRole('dialog', { name: 'Delete Options desk?' })
    expect(confirm).toHaveTextContent('Its chats stay, under OpenAlgo.')
    expect(api.deleted).toEqual([])

    await user.click(within(confirm).getByRole('button', { name: 'Delete' }))

    await waitFor(() => expect(api.deleted).toEqual([7]))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Delete Options desk?' })).toBeNull()
    )
    expect(screen.queryByRole('complementary', { name: 'Options desk' })).toBeNull()
    expect(heading()).toHaveTextContent('OpenAlgo')
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Options desk' })).toBeNull())
  })

  it('archives a bot after asking, and leaves its chat for a new one with the built-in bot', async () => {
    const user = userEvent.setup()
    renderAt('/agent/c/42')

    await user.click(await headerBot('Options desk'))
    await user.click(screen.getByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Archive' }))
    const confirm = await screen.findByRole('dialog', { name: 'Archive Options desk?' })
    expect(confirm).toHaveTextContent('every chat is kept')
    await user.click(within(confirm).getByRole('button', { name: 'Archive' }))

    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent$/))
    expect(api.bots[0]).toMatchObject({ id: 7, archived: true })
    expect(screen.queryByRole('complementary', { name: 'Options desk' })).toBeNull()
    expect(heading()).toHaveTextContent('OpenAlgo')
    expect(await screen.findByRole('button', { name: '1 archived' })).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Options desk' })).toBeNull()
  })

  it("opens the bot's panel at the switch a settings card names, then leaves the address", async () => {
    renderAt('/agent?bot=7&settings=details')

    const panel = await screen.findByRole('complementary', { name: 'Options desk' })
    expect(within(panel).getByText('May place orders')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent\?bot=7$/))
  })

  it("opens a chat's own bot at the switch a settings card names, on a fresh load", async () => {
    renderAt('/agent/c/42?settings=details')

    const panel = await screen.findByRole('complementary', { name: 'Options desk' })
    expect(within(panel).getByText('May place orders')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent\/c\/42$/))
  })

  it("opens the bot's Tools page for a card about its tools", async () => {
    renderAt('/agent?bot=7&settings=tools')

    const panel = await screen.findByRole('complementary', { name: 'Options desk' })
    expect(within(panel).getByRole('heading', { level: 3, name: 'Tools' })).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent\?bot=7$/))
  })

  it("opens the chat's bot from the header, and closes it from there too", async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    const about = await headerBot('Options desk')
    await user.click(about)
    expect(screen.getByRole('complementary', { name: 'Options desk' })).toBeInTheDocument()
    expect(about).toHaveAttribute('aria-expanded', 'true')

    await user.click(about)
    expect(screen.queryByRole('complementary', { name: 'Options desk' })).toBeNull()
  })

  it("opens what a bot remembers from its panel and from its row's menu", async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await user.click(await headerBot('Options desk'))
    await user.click(screen.getByRole('button', { name: /^Memory/ }))
    const sheet = await screen.findByRole('dialog', { name: "Options desk's memory" })
    expect(await within(sheet).findByLabelText('Notes')).toHaveValue('kept by 7')
    await user.click(within(sheet).getByRole('button', { name: 'Close' }))

    await user.click(await screen.findByRole('button', { name: 'Actions for OpenAlgo' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Memory' }))
    const builtin = await screen.findByRole('dialog', { name: "OpenAlgo's memory" })
    expect(await within(builtin).findByLabelText('Notes')).toHaveValue('kept by builtin')
  })

  it("opens a bot's journal on its panel's Journal tab, and a chat named there opens beside it", async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Journal' }))

    const panel = await screen.findByRole('complementary', { name: 'Options desk' })
    expect(within(panel).getByRole('tab', { name: 'Journal' })).toHaveAttribute(
      'aria-selected',
      'true'
    )
    await user.click(await within(panel).findByRole('link', { name: 'Weekly straddle' }))

    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/42'))
    await waitFor(() => expect(api.opened).toContain(42))
    expect(screen.getByRole('complementary', { name: 'Options desk' })).toBeInTheDocument()
  })

  it("shows the journal from the menu even when the bot's panel is on a page", async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=7')

    await user.click(await headerBot('Options desk'))
    const panel = screen.getByRole('complementary', { name: 'Options desk' })
    await user.click(within(panel).getByRole('button', { name: 'Settings' }))
    expect(within(panel).queryByRole('tab', { name: 'Journal' })).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Actions for Options desk' }))
    await user.click(screen.getByRole('menuitem', { name: 'Journal' }))

    expect(within(panel).getByRole('tab', { name: 'Journal' })).toHaveAttribute(
      'aria-selected',
      'true'
    )
    expect(await within(panel).findByText('The straddle is up 4 percent.')).toBeInTheDocument()
  })

  it('says so when a linked chat cannot be opened, and leaves the address on what is shown', async () => {
    renderAt('/agent/c/99')

    const alert = await screen.findByRole('alert')
    expect(within(alert).getByText('Conversation not found')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent$/))
    expect(heading()).toHaveTextContent('OpenAlgo')
  })
})

describe('AgentChat with a new bot', () => {
  const SCOUT: Bot = { ...DESK, id: 9, name: 'Scout', description: null, instructions: null }
  const card = () => screen.findByRole('region', { name: 'What should I help you with first?' })
  const composer = () => screen.getByLabelText('Message the agent')

  beforeEach(() => {
    api.bots = [DESK, SCOUT]
  })

  it('opens its first chat on the jobs it can set itself up for, and a pick asks it to', async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=9')

    await user.click(within(await card()).getByRole('button', { name: SETUP_JOBS[2] }))

    await waitFor(() => expect(api.sent).toHaveLength(1))
    expect(api.sent[0]).toMatchObject({ message: SETUP_JOBS[2], bot_id: SCOUT.id, setup: true })
  })

  it('takes the next message as the job after Something else', async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=9')

    await user.click(within(await card()).getByRole('button', { name: 'Something else' }))
    expect(
      screen.getByText('Your next message is the job Scout sets itself up for')
    ).toBeInTheDocument()
    expect(composer()).toHaveFocus()
    await user.type(composer(), 'Track my SIP holdings{Enter}')

    await waitFor(() => expect(api.sent).toHaveLength(1))
    expect(api.sent[0]).toMatchObject({ message: 'Track my SIP holdings', setup: true })
  })

  it('sends an ordinary first message once Something else is taken back', async () => {
    const user = userEvent.setup()
    renderAt('/agent?bot=9')

    await user.click(within(await card()).getByRole('button', { name: 'Something else' }))
    await user.click(screen.getByRole('button', { name: 'Back to the starting points' }))
    expect(await card()).toBeInTheDocument()
    await user.type(composer(), 'Hello{Enter}')

    await waitFor(() => expect(api.sent).toHaveLength(1))
    expect(api.sent[0]).not.toHaveProperty('setup')
  })

  it('offers no setup to a bot that already has instructions', async () => {
    renderAt('/agent?bot=7')

    expect(await screen.findByText('Ask Options desk')).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'What should I help you with first?' })).toBeNull()
  })
})
