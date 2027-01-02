/**
 * The two things this panel adds on top of the chat surface it reuses.
 *
 * Everything else here (the thread, the markdown, the tool timeline, the
 * composer) is the `/agent` page's own machinery and is tested where it lives.
 * What is only true on the chart is that the context is read when the message
 * is sent rather than when the panel opened, and that a suggestion chip fills
 * the box without sending. Both have an obvious wrong version that looks
 * identical on screen, which is why they are pinned here.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { BotRef, BotValues, BuiltinBot, InboxItem } from '@/api/agent'
import { UNDO_FRESH_START } from '@/components/agent/CompactionNote'
import { COMPACT_CONTEXT } from '@/components/agent/ContextRing'
import { chartMarkersFrom } from '@/lib/trading/backtestMarkers'
import type { ChartContext } from '@/lib/trading/chartContract'
import { BACKTEST_SPEC } from '@/test/backtestFixtures'
import { builtinBot } from '@/test/botFixtures'
import { modelInMenu, modelOfThisAi } from '@/test/modelMenu'
import { act, render, screen, userEvent, waitFor, within } from '@/test/test-utils'
import { AgentPanel } from './AgentPanel'

/** Every stream the panel opens, so the request body can be inspected. */
const streams: { path: string; body: Record<string, unknown> }[] = []

/** Frames the next turn will deliver, ahead of its done frame. */
let replies: unknown[] = []

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async (request: {
    path: string
    body: Record<string, unknown>
    onFrame: (frame: unknown) => void
  }) => {
    streams.push({ path: request.path, body: request.body })
    if (request.path.endsWith('/live') && replies.length === 0) return false
    for (const frame of replies) request.onFrame(frame)
    await open
    request.onFrame({ type: 'done', reason: 'stop' })
    return false
  },
}))

/** Holds a stream open once its frames are out. */
let open: Promise<void> | null = null

/** Every message sent while the chat answered. */
const followUps: unknown[] = []

vi.mock('@/api/agentFollowUps', () => ({
  sendFollowUp: async (_id: number, payload: unknown) => {
    followUps.push(payload)
    return { queue: [], action: 'steer', held: null, started: false }
  },
}))

/** Whether this instance has a usable model, for the setup gate. */
let configured = true

/** The operator's trading switch, as the config page stores it. */
let tradingOn = false

/** Whether the operator has asked to see what each answer used. */
let usageOn = false
/** And each step an answer took. */
let stepsOn = false
let colourOn: boolean | undefined

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: async () => [],
  getInbox: async () => ({ rows: inbox, count: inbox.length }),
  getStatus: async () => ({ configured, default_model_id: 1, model_count: 1 }),
  // The composer asks which model the turn will run on so it knows whether a
  // file may be attached, and the picker lists them. Most tests configure
  // none, and no model means the question cannot be answered, which is not a
  // reason to refuse a file.
  listModels: async () => models,
  listModelCatalog: async () => [],
  listBots: async () => ({
    bots: [],
    builtin: builtinBot(builtin),
    toolkits: [],
  }),
  getSettings: async () => ({
    data: {
      trading_enabled: tradingOn,
      show_usage: usageOn,
      show_tool_calls: stepsOn,
      color_user_bubbles: colourOn,
    },
    defaults: { trading_enabled: false },
  }),
  updateBot: async (bot: BotRef, values: BotValues) => {
    saved.push([bot, values])
    builtin = { ...builtin, ...values } as Partial<BuiltinBot>
    return builtinBot(builtin)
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
  listConversations: async (params: unknown) => {
    listed.push(params)
    return recentChats.map((id) => ({
      ...storedChat(id).conversation,
      title: 'Levels on RELIANCE',
      updated_at: '2026-12-04T09:00:00Z',
    }))
  },
  getConversation: async (id: number) => {
    const read = chats[id]
    if (!read) throw { response: { status: 404, data: { message: 'Conversation not found' } } }
    return read()
  },
  setConversationModel: (id: number, modelId: number | null) => move(id, modelId),
  compactConversation: async (conversationId: number, modelId: unknown) => {
    contextCalls.push(['compact', conversationId, modelId])
    return divider(conversationId, 'manual')
  },
  startFresh: async (conversationId: number) => {
    contextCalls.push(['fresh', conversationId, null])
    return divider(conversationId, 'fresh')
  },
  undoFreshStart: async (conversationId: number, messageId: number) => {
    contextCalls.push(['undo', conversationId, messageId])
  },
}))

/** Every compact and fresh start the panel asked for. */
const contextCalls: Array<[string, number, unknown]> = []

function divider(conversationId: number, by: string) {
  return {
    id: 90,
    conversation_id: conversationId,
    role: 'compaction',
    content: by === 'fresh' ? '' : 'Levels drawn on RELIANCE.',
    tools: [],
    notices: [{ type: 'compaction', by }],
    created_at: '2026-12-11T09:01:00Z',
  }
}
/** What waits on the trader. */
let inbox: InboxItem[] = []

/** What the trader changed of the built-in bot. */
let builtin: Partial<BuiltinBot> = {}

/** Every change saved to a bot, and every list of chats asked for. */
const saved: [BotRef, BotValues][] = []
const listed: unknown[] = []

/** How a chat is moved to another model. */
let move = async (id: number, modelId: number | null): Promise<unknown> => ({
  id,
  model_id: modelId,
})

/** The chats every list answers with. */
let recentChats = [7]

/** The stored chats, by id; the reads of each, in order. */
let chats: Record<number, () => Promise<unknown>> = {}

/** The registered models the picker offers; empty unless a test sets them. */
let models: Array<Record<string, unknown>> = []

function model(id: number, name: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    provider_kind: 'openai',
    model_name: name,
    display_name: name,
    base_url: null,
    enabled: true,
    is_default: false,
    supports_reasoning: false,
    default_reasoning_effort: 'off',
    supports_vision: false,
    tools_unreliable: false,
    last_tested_at: null,
    last_test_ok: true,
    last_test_error: null,
    has_api_key: true,
    api_key_fingerprint: null,
    ...extra,
  }
}

function context(overrides: Partial<ChartContext> = {}): ChartContext {
  return {
    symbol: 'RELIANCE',
    exchange: 'NSE',
    interval: 'D',
    chart_type: 'candlestick',
    bars_loaded: 400,
    visible_bars: 180,
    visible_from: 1772916803,
    visible_to: 1788468803,
    last_price: 1302.5,
    indicators: [],
    drawings: [],
    agent_groups: [],
    ...overrides,
  }
}

function wrap(node: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}>{node}</QueryClientProvider>)
}

function box(): HTMLTextAreaElement {
  return screen.getByLabelText('Message the agent') as HTMLTextAreaElement
}

beforeEach(() => {
  streams.length = 0
  followUps.length = 0
  contextCalls.length = 0
  open = null
  replies = []
  configured = true
  tradingOn = false
  usageOn = false
  stepsOn = false
  colourOn = undefined
  models = []
  builtin = {}
  saved.length = 0
  listed.length = 0
  recentChats = [7]
  chats = {}
  inbox = []
  localStorage.clear()
  sessionStorage.clear()
})

interface Stored {
  answer?: string
  running?: boolean
  opened_on?: 'trading' | null
  model_id?: number | null
}

/** A stored chat begun beside the chart, with an answer or still without one. */
function storedChat(
  id: number,
  { answer = '', running = false, opened_on = 'trading', model_id = null }: Stored = {}
) {
  const row = { conversation_id: id, tools: [], notices: [], created_at: '2026-12-04T09:00:00Z' }
  const asked = { ...row, id: id * 10, role: 'user', content: `Question in chat ${id}` }
  const answered = { ...row, id: id * 10 + 1, role: 'assistant', content: answer }
  return {
    conversation: {
      id,
      surface: 'chat',
      opened_on,
      model_id,
      running,
      title: '',
      user_id: 'trader',
    },
    messages: answer ? [asked, answered] : [asked],
    openRequests: [],
  }
}

describe('AgentPanel closed and opened again', () => {
  const panel = () => <AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />

  it('comes back to its chat and follows the answer still being written', async () => {
    replies = [
      { type: 'start', run_id: 'run-1', session_id: 's-1', conversation_id: 61 },
      { type: 'token', delta: 'Support holds.' },
    ]
    const { unmount } = wrap(panel())
    await userEvent.type(box(), 'read this chart{Enter}')
    await screen.findByText('Support holds.')
    unmount()

    chats[61] = async () => storedChat(61, { running: true })
    wrap(panel())

    expect(await screen.findByText('Question in chat 61')).toBeInTheDocument()
    expect(await screen.findByText('Support holds.')).toBeInTheDocument()
    expect(streams.map((stream) => stream.path)).toEqual(['/chat/stream', '/conversations/61/live'])
  })

  it('reads the chat again when its answer ended before the panel could follow it', async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    const reads = [storedChat(61, { running: true }), storedChat(61, { answer: 'It broke out.' })]
    chats[61] = async () => reads.shift()
    wrap(panel())

    expect(await screen.findByText('It broke out.')).toBeInTheDocument()
  })

  it('opens empty, and says nothing, when its chat was deleted', async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    wrap(panel())

    await waitFor(() => expect(sessionStorage.getItem('oa-trading-agent-chat')).toBeNull())
    expect(screen.getByText('Ask OpenAlgo about this chart')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('says so when its chat cannot be read, and keeps it for the next time', async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    chats[61] = async () => {
      throw new Error('offline')
    }
    wrap(panel())

    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(sessionStorage.getItem('oa-trading-agent-chat')).toBe('61')
  })

  it('never replaces a question asked while its chat was being read', async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    let answer = (_chat: unknown) => {}
    chats[61] = () => new Promise((resolve) => (answer = resolve))
    replies = [{ type: 'token', delta: 'Fresh answer.' }]
    wrap(panel())
    await userEvent.type(box(), 'a new question{Enter}')
    await screen.findByText('Fresh answer.')

    answer(storedChat(61, { answer: 'Old answer.' }))
    await new Promise((resolve) => setTimeout(resolve, 20))

    expect(screen.queryByText('Old answer.')).toBeNull()
    expect(screen.getByText('Fresh answer.')).toBeInTheDocument()
  })

  it('forgets its chat when a new one is started', async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    chats[61] = async () => storedChat(61, { answer: 'It broke out.' })
    wrap(panel())
    await screen.findByText('It broke out.')

    await userEvent.click(screen.getByRole('button', { name: 'Start a new conversation' }))

    expect(screen.getByText('Ask OpenAlgo about this chart')).toBeInTheDocument()
    expect(sessionStorage.getItem('oa-trading-agent-chat')).toBeNull()
  })
})

describe("AgentPanel and the Inbox's items", () => {
  const WAITING = {
    id: 5,
    conversation_id: 61,
    kind: 'approval',
    run_id: 'run-1',
    card: { source: 'api' },
  } as unknown as InboxItem
  const PAUSED = {
    type: 'confirm',
    run_id: 'run-1',
    session_id: 's-1',
    requirements: [
      {
        id: 'c1',
        tool_call_id: 'c1',
        tool_name: 'place_order',
        args: { symbol: 'SBIN', exchange: 'NSE', action: 'BUY', quantity: 1 },
        missing: [],
      },
    ],
  }
  const waiting = () => {
    const chat = storedChat(61, { answer: 'Shall I?' })
    return {
      ...chat,
      messages: [chat.messages[0], { ...chat.messages[1], notices: [PAUSED] }],
      openRequests: [WAITING],
    }
  }
  const panel = (open: number | null, onOpened = vi.fn()) => (
    <AgentPanel
      getChartContext={() => context()}
      onChartCommand={vi.fn()}
      openConversation={open}
      onOpened={onOpened}
    />
  )

  it("opens the chat the Inbox's link names and not the last one, its order still waiting", async () => {
    sessionStorage.setItem('oa-trading-agent-chat', '7')
    chats[7] = async () => storedChat(7, { answer: 'Old levels.' })
    chats[61] = async () => waiting()
    const opened = vi.fn()
    wrap(panel(61, opened))

    expect(await screen.findByText('Question in chat 61')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled()
    expect(screen.queryByText('Old levels.')).toBeNull()
    expect(opened).toHaveBeenCalledTimes(1)
  })

  it('says so when the chat the link names is gone', async () => {
    wrap(panel(61))

    expect(await screen.findByRole('alert')).toHaveTextContent(/not found|Could not open/)
  })

  it('shows the answer once the order is approved in the Inbox', async () => {
    chats[61] = async () => waiting()
    inbox = [WAITING]
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(<QueryClientProvider client={client}>{panel(61)}</QueryClientProvider>)
    expect(await screen.findByRole('button', { name: 'Approve' })).toBeEnabled()
    await waitFor(() => expect(client.getQueryData(['agent', 'inbox'])).toBeTruthy())

    const placed = { ...storedChat(61, { answer: 'Placed order SB-1.' }).messages[1], id: 612 }
    chats[61] = async () => ({
      ...waiting(),
      messages: [...waiting().messages, placed],
      openRequests: [],
    })
    inbox = []
    await client.invalidateQueries({ queryKey: ['agent', 'inbox'] })

    expect(await screen.findByText('Placed order SB-1.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Approve' })).toBeNull()
  })

  it('links to the Inbox with how many items wait on the trader', async () => {
    inbox = [WAITING, { ...WAITING, id: 6 }]
    wrap(panel(null))

    const link = await screen.findByRole('link', { name: 'Inbox, 2 waiting on you' })
    expect(link).toHaveAttribute('href', '/agent/inbox')
    expect(link).toHaveTextContent('2')
  })
})

describe('AgentPanel recent chats', () => {
  const panel = () => <AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />

  async function choose(name: RegExp | string) {
    await userEvent.click(await screen.findByRole('button', { name: 'Recent chats' }))
    await userEvent.click(await screen.findByRole('menuitem', { name }))
  }

  it("lists the panel's own chats and reopens one with its model", async () => {
    models = [
      model(1, 'gpt-4.1', { is_default: true }),
      model(2, 'claude-sonnet-5-5', { provider_kind: 'anthropic' }),
    ]
    chats[7] = async () => storedChat(7, { answer: 'Four levels held.', model_id: 2 })
    wrap(panel())

    await choose(/Levels on RELIANCE/)

    expect(await screen.findByText('Four levels held.')).toBeVisible()
    expect(listed).toContainEqual({ bot_id: 'builtin', opened_on: 'trading', limit: 20 })
    // The chat's own model shows in the picker, as on /agent.
    expect(await screen.findByRole('button', { name: /claude-sonnet-5-5/ })).toBeInTheDocument()

    await userEvent.type(box(), 'and the zones{Enter}')
    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body.conversation_id).toBe(7)
    expect(streams[0].body.surface).toBe('chart')
  })

  it('says so when the panel has no chats yet', async () => {
    recentChats = []
    wrap(panel())

    await userEvent.click(await screen.findByRole('button', { name: 'Recent chats' }))

    expect(await screen.findByText(/No chats yet/)).toBeInTheDocument()
    expect(screen.queryByRole('menuitem')).toBeNull()
  })

  it('opens its chat in the Agent page', async () => {
    chats[7] = async () => storedChat(7, { answer: 'Four levels held.' })
    wrap(panel())
    await choose(/Levels on RELIANCE/)
    await screen.findByText('Four levels held.')

    await choose('Open this chat in the Agent page')

    await waitFor(() => expect(window.location.pathname).toBe('/agent/c/7'))
  })

  it('leaves a chat opened on the Agent page there', async () => {
    chats[41] = async () => storedChat(41, { answer: 'Here.', opened_on: null })
    wrap(
      <AgentPanel
        getChartContext={() => context()}
        onChartCommand={vi.fn()}
        openConversation={41}
        onOpened={vi.fn()}
      />
    )

    expect(await screen.findByText(/opened on the Agent page/)).toBeInTheDocument()
    expect(screen.queryByText('Here.')).not.toBeInTheDocument()
  })
})

describe('AgentPanel context', () => {
  /** Put the chat of `storedChat(61)` beside the chart. */
  async function opened() {
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await screen.findByText('It broke out.')
  }

  it('starts fresh beside the chart and takes it back', async () => {
    chats[61] = async () => storedChat(61, { answer: 'It broke out.' })
    await opened()

    await userEvent.type(box(), '{Control>}{Shift>}K{/Shift}{/Control}')
    const line = await screen.findByTestId('fresh-start-divider')
    await userEvent.click(within(line).getByRole('button', { name: UNDO_FRESH_START }))

    await waitFor(() => expect(screen.queryByTestId('fresh-start-divider')).toBeNull())
    expect(contextCalls).toEqual([
      ['fresh', 61, null],
      ['undo', 61, 90],
    ])
  })

  it("rings the window of the bot's own model, not the default's", async () => {
    models = [
      model(1, 'default-one', { is_default: true, context_window: 200_000 }),
      model(2, 'own-one', { context_window: 300_000 }),
    ]
    builtin = { model_id: 2 }
    replies = [
      { type: 'token', delta: 'Support holds.' },
      { type: 'usage', input_tokens: 1, output_tokens: 1, context_tokens: 150_000 },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await userEvent.type(box(), 'read this chart{Enter}')

    await waitFor(() =>
      expect(screen.getByTestId('context-ring')).toHaveAccessibleName('Context: 50% used')
    )
  })

  it('compacts with the model the chat runs on', async () => {
    models = [model(1, 'default-one', { is_default: true }), model(2, 'other-one')]
    chats[61] = async () => {
      const chat = storedChat(61, { answer: 'It broke out.' })
      return { ...chat, conversation: { ...chat.conversation, model_id: 2 } }
    }
    await opened()

    await userEvent.click(await screen.findByTestId('context-ring'))
    await userEvent.click(await screen.findByRole('button', { name: COMPACT_CONTEXT }))

    expect(await screen.findByTestId('compaction-divider')).toBeInTheDocument()
    expect(contextCalls).toEqual([['compact', 61, 2]])
  })
})

describe('AgentPanel token usage', () => {
  it.each([
    [false, 0],
    [true, 1],
  ])('is shown under an answer only when it is switched on: %s', async (on, shown) => {
    usageOn = on
    replies = [
      { type: 'token', delta: 'Support holds.' },
      { type: 'usage', input_tokens: 1024, output_tokens: 180, total_tokens: 1204, cost_usd: 0.01 },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')
    await screen.findByText('Support holds.')

    expect(screen.queryAllByText('1,024 in')).toHaveLength(shown)
  })
})

describe('the steps of an answer beside the chart', () => {
  it.each([
    [false, 0],
    [true, 1],
  ])('show only when they are switched on: %s', async (on, shown) => {
    stepsOn = on
    replies = [
      { type: 'tool_start', id: 'a', name: 'get_quotes', args: {} },
      { type: 'tool_end', id: 'a', name: 'get_quotes', ok: true, result: 'x', duration: 1 },
      { type: 'token', delta: 'Support holds.' },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')
    await screen.findByText('Support holds.')

    expect(screen.queryAllByTestId('tool-step')).toHaveLength(shown)
  })
})

describe("the trader's messages beside the chart", () => {
  it.each([
    ["the bot's colour", undefined, false],
    ["the theme's colour", false, true],
  ])('wear %s', async (_whose, stored, theme) => {
    colourOn = stored
    replies = [{ type: 'token', delta: 'Support holds.' }]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')
    await screen.findByText('Support holds.')

    expect(screen.getByTestId('user-bubble').classList.contains('bg-primary')).toBe(theme)
  })
})

describe('AgentPanel message times', () => {
  it('has one time line above a question and the answer that follows it', async () => {
    replies = [{ type: 'token', delta: 'Support holds.' }]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')
    await screen.findByText('Support holds.')

    expect(screen.getByTestId('time-stamp')).toHaveTextContent(/^Today /)
  })
})

describe('AgentPanel chart commands', () => {
  it('hands a draw command straight to the terminal', async () => {
    const commands = [
      {
        op: 'draw',
        group: 'levels',
        shapes: [{ kind: 'level', price: 1271, tone: 'bullish', id: 'ai:levels:0' }],
      },
    ]
    replies = [{ type: 'chart_command', commands }]
    const onChartCommand = vi.fn()
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={onChartCommand} />)

    await userEvent.type(box(), 'draw the levels{Enter}')

    // Delivered as it came off the wire. What each op means is the terminal's
    // business, and chartContract.test.ts is where that is pinned.
    await waitFor(() => expect(onChartCommand).toHaveBeenCalledWith(commands))
  })
})

describe('AgentPanel chart context', () => {
  it('reads the chart at send time, not at mount', async () => {
    // The operator opens the panel on one instrument and then loads another
    // before asking anything. A context captured at mount would have the agent
    // analysing the chart they used to be looking at.
    let current = context({ symbol: 'RELIANCE', interval: 'D' })
    const getChartContext = vi.fn(() => current)
    wrap(<AgentPanel getChartContext={getChartContext} onChartCommand={vi.fn()} />)

    expect(getChartContext).not.toHaveBeenCalled()

    current = context({ symbol: 'INFY', interval: '15m' })
    await userEvent.type(box(), 'what is the trend{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].path).toBe('/chat/stream')
    expect(streams[0].body.chart_context).toMatchObject({ symbol: 'INFY', interval: '15m' })
  })

  it('runs on the chart surface and asks for no order tools while trading is off', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body.surface).toBe('chart')
    // The operator's switch is off, so the panel does not even ask: the backend
    // then builds no order tool into the run's schema at all.
    expect(streams[0].body.trading_enabled).toBe(false)
  })

  it('asks for order tools when the operator has trading on', async () => {
    tradingOn = true
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await screen.findByText(/wait for your approval/)
    await userEvent.type(box(), 'buy 1 share of RELIANCE{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body.surface).toBe('chart')
    expect(streams[0].body.trading_enabled).toBe(true)
  })

  it('shows the approval card when an order pauses the run', async () => {
    tradingOn = true
    replies = [
      {
        type: 'confirm',
        run_id: 'run-1',
        session_id: 'session-1',
        requirements: [
          {
            id: 'req-1',
            tool_call_id: 'call-1',
            tool_name: 'place_order',
            args: { symbol: 'RELIANCE', exchange: 'NSE', action: 'BUY', quantity: 1 },
            kind: 'confirmation',
          },
        ],
      },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await screen.findByText(/wait for your approval/)
    await userEvent.type(box(), 'buy 1 share of RELIANCE{Enter}')

    expect(await screen.findByText('This turn is waiting for your approval.')).toBeInTheDocument()
    // Enabled once the turn has stopped running, a moment after the card.
    await waitFor(() => expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled())
    expect(screen.getByRole('button', { name: 'Reject' })).toBeEnabled()
  })

  it('refuses to approve an order whose details never arrived', async () => {
    tradingOn = true
    replies = [
      {
        type: 'confirm',
        run_id: 'run-1',
        session_id: 'session-1',
        requirements: [
          {
            id: 'req-1',
            tool_call_id: 'call-1',
            tool_name: 'place_order',
            args: {},
            missing: ['exchange', 'symbol'],
          },
        ],
      },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await screen.findByText(/wait for your approval/)
    await userEvent.type(box(), 'buy RELIANCE{Enter}')

    expect(
      await screen.findByText(/details did not arrive \(exchange, symbol\)/)
    ).toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Reject' })).toBeEnabled())
    expect(screen.getByRole('button', { name: 'Approve' })).toBeDisabled()
  })

  it('still approves a tool that takes no arguments at all', async () => {
    // cancel_all_orders and close_all_positions have no arguments, so empty
    // arguments are complete, not lost.
    tradingOn = true
    replies = [
      {
        type: 'confirm',
        run_id: 'run-1',
        session_id: 'session-1',
        requirements: [
          {
            id: 'req-1',
            tool_call_id: 'call-1',
            tool_name: 'cancel_all_orders',
            args: {},
            missing: [],
          },
        ],
      },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await screen.findByText(/wait for your approval/)
    await userEvent.type(box(), 'cancel all my orders{Enter}')

    expect(await screen.findByText('This turn is waiting for your approval.')).toBeInTheDocument()
    expect(screen.queryByText(/details did not arrive/)).not.toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled())
  })

  it('sends no context when nothing is charted', async () => {
    wrap(<AgentPanel getChartContext={() => null} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'hello{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body.chart_context).toBeUndefined()
  })
})

describe('AgentPanel while the chat answers', () => {
  it('sends a message with the chart as it is now, for the running answer', async () => {
    replies = [{ type: 'token', delta: 'Still looking' }]
    let end = () => {}
    open = new Promise((resolve) => {
      end = resolve
    })
    chats[7] = async () => storedChat(7, { running: true })
    sessionStorage.setItem('oa-trading-agent-chat', '7')
    let charted = context()
    wrap(<AgentPanel getChartContext={() => charted} onChartCommand={vi.fn()} />)
    await screen.findByRole('button', { name: 'Stop the running turn' })
    expect(box()).toHaveAttribute('placeholder', expect.stringMatching(/^OpenAlgo is working/))

    charted = context({ symbol: 'INFY' })
    await userEvent.type(box(), 'And now?{Enter}')

    await waitFor(() => expect(followUps).toHaveLength(1))
    expect(followUps[0]).toMatchObject({
      message: 'And now?',
      follow_up: 'steer',
      surface: 'chart',
      chart_context: { symbol: 'INFY' },
    })
    act(() => end())
  })
})

describe('AgentPanel questions', () => {
  it('sends the picked answer about the chart, with web search as it was', async () => {
    const options = [{ label: 'Weekly' }, { label: 'Monthly' }]
    replies = [
      { type: 'start', run_id: 'run-1', session_id: 's-1', conversation_id: 7 },
      { type: 'question', id: 'q_1', questions: [{ question: 'Which expiry?', options }] },
    ]
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.click(screen.getByRole('button', { name: 'Add to this message' }))
    await userEvent.click(await screen.findByRole('menuitemcheckbox', { name: 'Web search' }))
    await userEvent.type(box(), 'Sell a straddle{Enter}')
    const weekly = await screen.findByRole('button', { name: 'Weekly' })
    replies = [{ type: 'token', delta: 'Weekly it is.' }]
    await userEvent.click(weekly)

    await waitFor(() => expect(streams).toHaveLength(2))
    expect(streams[1].body).toMatchObject({
      message: 'Q: Which expiry?\nA: Weekly',
      conversation_id: 7,
      web_search: false,
      chart_context: { symbol: 'RELIANCE' },
    })
    expect(await screen.findByRole('region', { name: 'Questions asked' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Weekly' })).toBeNull()
  })
})

describe('AgentPanel suggestion chips', () => {
  it('fills the composer and sends nothing', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await userEvent.click(screen.getByRole('button', { name: 'Analyse this chart' }))

    // The instrument comes from the live context, so the chip is about the
    // chart in front of the operator rather than a generic prompt.
    expect(box().value).toBe('Analyse the RELIANCE D chart: trend, structure and momentum.')
    expect(streams).toHaveLength(0)
    // Sending stays the operator's action, and theirs alone.
    expect(screen.getByRole('button', { name: 'Send the message' })).toBeEnabled()
  })

  it('keeps what the operator was already writing', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await userEvent.type(box(), 'ignore the gap')
    await userEvent.click(screen.getByRole('button', { name: 'Candlestick patterns' }))

    expect(box().value).toBe(
      'ignore the gap\nIdentify the candlestick patterns on this chart and mark them.'
    )
    expect(streams).toHaveLength(0)
  })

  it('offers a chart-shaped starting point rather than a menu', () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    for (const label of [
      'Analyse this chart',
      'Draw demand and supply',
      'Candlestick patterns',
      'Read my drawings',
    ]) {
      expect(screen.getByRole('button', { name: label })).toBeInTheDocument()
    }
  })
})

/**
 * The composer's own controls, tested here rather than against `onSend`
 * because what matters is the request the server receives. The panel is the
 * cheapest place to see one: it already mounts the whole stream path.
 */
describe('AgentPanel composer controls', () => {
  it('withholds web search from the turn when the switch is off', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await userEvent.click(screen.getByRole('button', { name: 'Add to this message' }))
    await userEvent.click(await screen.findByRole('menuitemcheckbox', { name: 'Web search' }))
    await userEvent.type(box(), 'what is the news on this{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    // Only the off case is transmitted. Absent means on, which is the default
    // the backend had before the switch existed.
    expect(streams[0].body.web_search).toBe(false)
  })

  it('leaves web search alone when the switch is untouched', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)
    await userEvent.type(box(), 'read this chart{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body.web_search).toBeUndefined()
  })

  it('sends an attached file in the body the backend parses', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await userEvent.upload(
      screen.getByLabelText('Choose files to attach'),
      new File(['symbol,qty\nRELIANCE,10\n'], 'book.csv', { type: 'text/csv' })
    )
    await screen.findByText('book.csv')
    await userEvent.type(box(), 'what is in this{Enter}')

    await waitFor(() => expect(streams).toHaveLength(1))
    const files = streams[0].body.attachments as { name: string; mime: string; data: string }[]
    expect(files).toHaveLength(1)
    expect(files[0].name).toBe('book.csv')
    expect(files[0].mime).toBe('text/csv')
    // A data URL, which is what the server's decoder accepts alongside bare
    // base64, and what FileReader produces without a re-encoding step.
    expect(files[0].data.startsWith('data:')).toBe(true)
    // The message still carries the question. A file is not one.
    expect(streams[0].body.message).toBe('what is in this')
  })

  it('offers the chart screenshot, because this surface has a chart', async () => {
    const capture = vi.fn().mockResolvedValue(null)
    wrap(
      <AgentPanel
        getChartContext={() => context()}
        onChartCommand={vi.fn()}
        onCaptureChart={capture}
      />
    )

    await userEvent.click(screen.getByRole('button', { name: 'Add to this message' }))
    expect(
      await screen.findByRole('menuitem', { name: 'Attach chart screenshot' })
    ).toBeInTheDocument()
  })
})

/**
 * The setup gate, which this panel shares with `/agent` rather than
 * reimplementing. A composer that takes a question an unconfigured instance
 * cannot answer is worse than one that explains itself.
 */
describe('AgentPanel setup gate', () => {
  it('asks for a model instead of a question when none is configured', async () => {
    configured = false
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    expect(await screen.findByText('Set up your agent')).toBeInTheDocument()
    expect(screen.queryByLabelText('Message the agent')).not.toBeInTheDocument()
    expect(streams).toHaveLength(0)
  })

  it('shows the composer once one is', async () => {
    wrap(<AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />)

    await waitFor(() => expect(screen.getByLabelText('Message the agent')).toBeInTheDocument())
    expect(screen.queryByText('Set up your agent')).not.toBeInTheDocument()
  })
})

describe('AgentPanel draws and edits the built-in bot', () => {
  const real = window.matchMedia
  // Motion is off, so the bot's panel closes at once: no animation ends in jsdom.
  beforeEach(() => {
    const off = (query: string) => ({ ...real(query), matches: query.includes('reduce') })
    Object.defineProperty(window, 'matchMedia', { configurable: true, writable: true, value: off })
  })
  afterEach(() => {
    Object.defineProperty(window, 'matchMedia', { configurable: true, writable: true, value: real })
  })

  const panel = () => <AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />

  it('draws the green hexagon and the name on a new install', async () => {
    wrap(panel())

    const header = await screen.findByRole('button', { name: 'OpenAlgo' })
    expect(header.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'hexagon')
    expect(screen.getByText('Ask OpenAlgo about this chart')).toBeInTheDocument()
  })

  it('draws the look and name the trader gave it, and answers as no other bot', async () => {
    builtin = { name: 'Desk', color: 'purple', shape: 'star' }
    wrap(panel())

    const header = await screen.findByRole('button', { name: 'Desk' })
    expect(header.querySelector('svg')).toHaveAttribute('data-mascot-shape', 'star')
    expect(screen.getByText('Ask Desk about this chart')).toBeInTheDocument()
    expect(screen.getByPlaceholderText('Ask Desk about this chart')).toBeInTheDocument()
    await userEvent.type(box(), 'read this chart{Enter}')
    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body).not.toHaveProperty('bot_id')
  })

  it('works in its colour under the answer it is writing', async () => {
    builtin = { name: 'Desk', color: '#12ab34' }
    let end = () => {}
    open = new Promise((resolve) => {
      end = resolve
    })
    wrap(panel())
    await screen.findByRole('button', { name: 'Desk' })

    await userEvent.type(box(), 'read this chart{Enter}')

    const dots = await screen.findByTestId('working-dots')
    expect(dots.firstElementChild).toHaveStyle({ backgroundColor: '#12ab34' })
    await act(async () => end())
  })

  it('opens its panel over the column, and a change there is saved to it', async () => {
    const user = userEvent.setup()
    wrap(panel())

    await user.click(await screen.findByRole('button', { name: 'OpenAlgo' }))
    const about = await screen.findByRole('complementary', { name: 'OpenAlgo' })
    await user.click(within(about).getByRole('switch', { name: 'Trade in the sandbox' }))

    await waitFor(() => expect(saved).toEqual([['builtin', { paper: true }]]))
    expect(within(about).queryByRole('button', { name: /^Delete/ })).toBeNull()
  })

  it('opens what it remembers from its panel', async () => {
    const user = userEvent.setup()
    wrap(panel())

    await user.click(await screen.findByRole('button', { name: 'OpenAlgo' }))
    const about = await screen.findByRole('complementary', { name: 'OpenAlgo' })
    await user.click(within(about).getByRole('button', { name: /^Memory/ }))

    const sheet = await screen.findByRole('dialog', { name: "OpenAlgo's memory" })
    expect(await within(sheet).findByLabelText('Notes')).toHaveValue('kept by builtin')
  })

  it('follows its model, which the server reads, until another is picked here', async () => {
    models = [model(1, 'gpt-4.1', { is_default: true }), model(2, 'gpt-5.1')]
    builtin = { name: 'Ava', model_id: 2 }
    const user = userEvent.setup()
    wrap(panel())

    const picker = await screen.findByRole('button', { name: /gpt-5\.1/ })
    await user.type(box(), 'read this chart{Enter}')
    await waitFor(() => expect(streams).toHaveLength(1))
    expect(streams[0].body).not.toHaveProperty('model_id')

    await user.click(picker)
    expect(await screen.findByRole('menuitemradio', { name: /Use Ava's model/ })).toBeChecked()
    await user.click(await modelOfThisAi(/gpt-4\.1/))
    await user.type(box(), 'and now{Enter}')
    await waitFor(() => expect(streams).toHaveLength(2))
    expect(streams[1].body.model_id).toBe(1)
  })

  it('reopens a chat asked beside the chart, and says so when that one is gone', async () => {
    const user = userEvent.setup()
    wrap(panel())
    await user.click(await screen.findByRole('button', { name: 'OpenAlgo' }))
    await user.click(await screen.findByRole('button', { name: /^Levels on RELIANCE/ }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Conversation not found')

    chats[7] = async () => storedChat(7, { answer: 'Four levels held.' })
    await user.click(screen.getByRole('button', { name: 'OpenAlgo' }))
    await user.click(await screen.findByRole('button', { name: /^Levels on RELIANCE/ }))

    expect(await screen.findByText('Four levels held.')).toBeInTheDocument()
    // The bot's panel lists every chat of the bot, as it does on /agent.
    expect(listed).toContainEqual(expect.objectContaining({ surface: ['chat', 'voice'] }))
  })

  it('opens a chat begun on the Agent page there, from the list of every chat', async () => {
    chats[7] = async () => storedChat(7, { answer: 'Four levels held.', opened_on: null })
    const user = userEvent.setup()
    wrap(panel())
    await user.click(await screen.findByRole('button', { name: 'OpenAlgo' }))
    await user.click(await screen.findByRole('button', { name: /^Levels on RELIANCE/ }))

    await waitFor(() => expect(window.location.pathname).toBe('/agent/c/7'))
    expect(screen.queryByText('Four levels held.')).toBeNull()
  })

  it('stays on a new chat started while the chosen one was still being read', async () => {
    let answer = (_chat: unknown) => {}
    chats[7] = () => new Promise((resolve) => (answer = resolve))
    const user = userEvent.setup()
    wrap(panel())
    await user.type(box(), 'read this chart{Enter}')
    await waitFor(() => expect(streams).toHaveLength(1))
    await user.click(await screen.findByRole('button', { name: 'OpenAlgo' }))
    await user.click(await screen.findByRole('button', { name: /^Levels on RELIANCE/ }))
    await user.click(screen.getByRole('button', { name: 'Start a new conversation' }))

    await act(async () => answer(storedChat(7, { answer: 'Four levels held.' })))

    expect(screen.queryByText('Four levels held.')).toBeNull()
    expect(screen.queryByText('read this chart')).toBeNull()
  })

  it.each([
    [false, true, 'Trading is off in the agent settings, so it places no orders.'],
    [true, false, 'May place orders is off for OpenAlgo, so it places none.'],
    [true, true, 'Orders you ask for wait for your approval here before they are placed.'],
  ])('says whether an order can be asked for: account %s, bot %s', async (account, bot, line) => {
    tradingOn = account
    builtin = { may_trade: bot }
    wrap(panel())

    expect(await screen.findByText(line, { exact: false })).toBeInTheDocument()
  })
})

describe('AgentPanel model choice', () => {
  const both = () => [
    model(1, 'gpt-4.1', { is_default: true }),
    model(2, 'claude-sonnet-5-5', { provider_kind: 'anthropic' }),
  ]
  const panel = () => <AgentPanel getChartContext={() => context()} onChartCommand={vi.fn()} />

  async function ask() {
    await userEvent.type(box(), 'read this chart{Enter}')
    await waitFor(() => expect(streams).toHaveLength(1))
  }

  it('runs on the default while there is one, whatever was picked last', async () => {
    models = both()
    localStorage.setItem('oa-agent-model', '2')
    wrap(panel())

    expect(await screen.findByRole('button', { name: /gpt-4\.1/ })).toBeInTheDocument()
    await ask()
    expect(streams[0].body).not.toHaveProperty('model_id')
  })

  it('runs on the model picked last, on /agent too, while none is the default', async () => {
    models = both().map((row) => ({ ...row, is_default: false }))
    localStorage.setItem('oa-agent-model', '2')
    wrap(panel())

    expect(await screen.findByRole('button', { name: /claude-sonnet-5-5/ })).toBeInTheDocument()
    await ask()
    expect(streams[0].body.model_id).toBe(2)

    // Another tab picks another model: this chat keeps the one it started on.
    localStorage.setItem('oa-agent-model', '1')
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'oa-agent-model' }))
    })
    await userEvent.type(box(), 'and now{Enter}')
    await waitFor(() => expect(streams).toHaveLength(2))
    expect(streams[1].body.model_id).toBe(2)
  })

  it('comes back to its chat on the model of that chat', async () => {
    models = both()
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    const read = storedChat(61, { answer: 'It broke out.' })
    chats[61] = async () => ({ ...read, conversation: { ...read.conversation, model_id: 2 } })
    wrap(panel())

    expect(await screen.findByRole('button', { name: /claude-sonnet-5-5/ })).toBeInTheDocument()
    await ask()
    expect(streams[0].body.model_id).toBe(2)

    await userEvent.click(screen.getByRole('button', { name: 'Start a new conversation' }))
    expect(await screen.findByRole('button', { name: /gpt-4\.1/ })).toBeInTheDocument()
  })

  it('moves its stored chat to the model picked, and says when it could not', async () => {
    models = both()
    sessionStorage.setItem('oa-trading-agent-chat', '61')
    chats[61] = async () => storedChat(61, { answer: 'It broke out.' })
    wrap(panel())
    await screen.findByText('It broke out.')
    const pickSonnet = async () => {
      await userEvent.click(await screen.findByRole('button', { name: /^Model gpt-4\.1/ }))
      await userEvent.click(await modelInMenu('Anthropic', /^claude-sonnet/))
    }

    move = async () => {
      throw { response: { data: { message: 'model_id names no enabled model' } } }
    }
    await pickSonnet()
    expect(await screen.findByText('model_id names no enabled model')).toBeInTheDocument()

    move = async (id, modelId) => ({ id, model_id: modelId })
    await pickSonnet()
    expect(await screen.findByRole('button', { name: /claude-sonnet-5-5/ })).toBeInTheDocument()
    expect(screen.queryByText('model_id names no enabled model')).not.toBeInTheDocument()
  })

  it('forgets a remembered model that is no longer enabled', async () => {
    models = [model(1, 'gpt-4.1'), model(2, 'old-model', { enabled: false })]
    localStorage.setItem('oa-agent-model', '2')
    wrap(panel())

    await waitFor(() => expect(localStorage.getItem('oa-agent-model')).toBeNull())
    await ask()
    expect(streams[0].body).not.toHaveProperty('model_id')
  })
})

describe('AgentPanel backtest card', () => {
  const card = { type: 'viz', kind: 'backtest', spec: BACKTEST_SPEC, title: 'Backtest', source: '' }

  it('draws the card and puts its trades on the chart that shows its symbol', async () => {
    replies = [card]
    const onMarkBacktest = vi.fn(() => true)
    wrap(
      <AgentPanel
        getChartContext={() => context({ symbol: 'SBIN' })}
        onChartCommand={vi.fn()}
        onMarkBacktest={onMarkBacktest}
      />
    )

    await userEvent.type(box(), 'backtest a supertrend on SBIN{Enter}')
    await userEvent.click(await screen.findByRole('button', { name: 'Show trades on chart' }))

    expect(screen.getByText('Backtest: SupertrendLong')).toBeInTheDocument()
    expect(onMarkBacktest).toHaveBeenCalledWith(chartMarkersFrom(BACKTEST_SPEC.markers))
  })

  it('offers no chart button when the chart shows another symbol', async () => {
    replies = [card]
    wrap(
      <AgentPanel
        getChartContext={() => context({ symbol: 'RELIANCE' })}
        onChartCommand={vi.fn()}
        onMarkBacktest={vi.fn()}
      />
    )

    await userEvent.type(box(), 'backtest a supertrend on SBIN{Enter}')

    expect(await screen.findByText('Backtest: SupertrendLong')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Show trades on chart' })).not.toBeInTheDocument()
  })

  it('offers no chart button when the chart shows the symbol at another interval', async () => {
    replies = [card]
    wrap(
      <AgentPanel
        getChartContext={() => context({ symbol: 'SBIN', interval: '5m' })}
        onChartCommand={vi.fn()}
        onMarkBacktest={vi.fn()}
      />
    )

    await userEvent.type(box(), 'backtest a supertrend on SBIN{Enter}')

    expect(await screen.findByText('Backtest: SupertrendLong')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Show trades on chart' })).not.toBeInTheDocument()
  })
})
