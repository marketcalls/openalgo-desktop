/**
 * A view and the message box of the same chat, with the real box: what a
 * view's button writes waits in it for the trader, whether the chat answers, a
 * message waits or one is being edited; what the trader picks goes to no
 * message at all, and is kept when a message is taken into the answer.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChatMessage, QueuedMessage } from '@/api/agent'
import type { FollowUpPayload } from '@/api/agentFollowUps'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
// Loaded here: the library a view is drawn with outlasts a test's time.
import '@/components/agent/viz/OpenUiViz'
import AgentChat from './AgentChat'

const CHAT = 41
const VIEW = '0a1b2c3d4e5f'
const AT = '2026-12-06T10:00:00'

// The check walks every computed style of the library's sheet for each press.
const user = userEvent.setup({ pointerEventsCheck: 0 })

const PROGRAM = [
  'root = Col([row, tfs, t])',
  '$tf = "15m"',
  'row = Row([ask, buy])',
  'ask = Button("Ask", @ToAssistant("Explain the move"))',
  'buy = Button("Buy 1", @FillOrderTicket("SBIN", "NSE", "BUY", 1))',
  'tfs = SegmentedControl($tf, [{value: "5m", label: "5 min"}, {value: "15m", label: "15 min"}])',
  'h = Query("history", {symbol: "INFY", exchange: "NSE", interval: $tf}, {})',
  't = Table(["Time"], @Each(h.candles, "c", [c.timestamp]))',
].join('\n')

const server = vi.hoisted(() => ({
  rows: [] as ChatMessage[],
  running: false,
  waiting: [] as QueuedMessage[],
  /** Every call that asks, sends in, queues, sends on or takes back a message. */
  messages: [] as unknown[],
  frame: (_: AgentFrame) => {},
}))
const client = vi.hoisted(() => ({ post: vi.fn(), put: vi.fn() }))

vi.mock('@/api/client', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/client')>()),
  webClient: client,
}))
vi.mock('@/lib/MarketDataManager', () => import('@/test/marketDataHarness'))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async ({ path, onFrame }: AgentStreamRequest) => {
    if (path.endsWith('/live')) server.frame = onFrame
    else server.messages.push(path)
    await new Promise<void>(() => {})
    return false
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => [],
  getSettings: async () => ({ data: { trading_enabled: true, follow_up_default: 'steer' } }),
  getVoiceConfig: async () => ({ data: {} }),
  listQueued: async () => server.waiting,
  deleteQueued: async (_chat: number, id: number) => {
    server.messages.push(['taken back', id])
    server.waiting = server.waiting.filter((item) => item.id !== id)
    return server.waiting
  },
  getConversation: async (id: number) => ({
    conversation: { id, title: 'Infosys', surface: 'chat', running: server.running },
    messages: server.rows,
    openRequests: [],
  }),
}))

vi.mock('@/api/agentFollowUps', () => ({
  sendFollowUp: async (_chat: number, payload: FollowUpPayload) => {
    server.messages.push([payload.follow_up, payload.message])
    return { queue: [], action: payload.follow_up, held: null, started: false }
  },
  steerWaiting: async () => {
    server.messages.push('sent on')
    return { steered: false, held: null, started: true, data: [] }
  },
}))

vi.mock('@/components/agent/ConversationSidebar', () => ({ ConversationSidebar: () => null }))
vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => null }))

function row(
  id: number,
  role: ChatMessage['role'],
  content: string,
  notices: ChatMessage['notices'] = []
): ChatMessage {
  return { id, conversation_id: CHAT, role, content, tools: [], notices, created_at: AT }
}

const QUESTION = row(5, 'user', 'How is INFY?')
const DRAWN = row(6, 'assistant', 'Here it is.', [{ type: 'ui', content: PROGRAM, view: VIEW }])

function open() {
  const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queries}>
      <MemoryRouter initialEntries={[`/agent/c/${CHAT}`]}>
        <Routes>
          <Route path="/agent/c/:conversationId" element={<AgentChat />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

const box = () => screen.getByLabelText('Message the agent')
const press = async (name: string) =>
  user.click(await screen.findByText(name, {}, { timeout: 5000 }))
const answering = () => screen.findByLabelText('Stop the running turn')
const picked = () => screen.getByText('5 min').closest('[role="radio"]')
const KEPT = [
  [`/agent/api/views/${CHAT}/${VIEW}/state`, { state: expect.objectContaining({ $tf: '5m' }) }],
]

beforeEach(() => {
  server.rows = [QUESTION, DRAWN]
  server.running = false
  server.waiting = []
  server.messages = []
  client.put.mockReset().mockResolvedValue({ data: { status: 'success' } })
  client.post.mockReset().mockResolvedValue({
    data: { status: 'success', data: { candles: [] }, source: 'History', as_of: 1, cached: false },
  })
})

describe("what a view's button writes", () => {
  it.each([false, true])('waits in the box for the trader (the chat answers: %s)', async (on) => {
    server.running = on
    server.rows = on ? [QUESTION, DRAWN, row(7, 'user', 'And TCS?')] : [QUESTION, DRAWN]
    open()
    if (on) await answering()

    await press('Ask')
    await press('Buy 1')

    const written = 'Explain the move\nBuy 1 unit of SBIN on NSE at market.'
    expect(box()).toHaveValue(written)
    expect(box()).toHaveFocus()
    expect(server.messages).toEqual([])

    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(server.messages).toEqual(on ? [['steer', written]] : ['/chat/stream'])
    )
  })

  it('goes under a waiting message being edited, which stays taken back', async () => {
    server.running = true
    server.rows = [QUESTION, DRAWN, row(7, 'user', 'And TCS?')]
    server.waiting = [
      { id: 3, conversation_id: CHAT, content: 'And WIPRO?', created_at: AT },
      { id: 4, conversation_id: CHAT, content: 'And HCL?', created_at: AT },
    ]
    open()
    await user.click(await screen.findByLabelText('Edit queued message 1 of 2'))
    await waitFor(() => expect(box()).toHaveValue('And WIPRO?'))

    await press('Ask')

    expect(box()).toHaveValue('And WIPRO?\nExplain the move')
    expect(server.messages).toEqual([['taken back', 3]])
    expect(within(screen.getByLabelText('Queued messages')).getByText('And HCL?')).toBeVisible()
    expect(screen.queryByText('And WIPRO?', { selector: 'span' })).toBeNull()
  })
})

describe('what the trader picks in a view', () => {
  it('is kept with the view, and is no message', async () => {
    server.running = true
    server.rows = [QUESTION, DRAWN, row(7, 'user', 'And TCS?')]
    open()
    await press('5 min')

    await waitFor(() => expect(client.put.mock.calls).toEqual(KEPT), { timeout: 3000 })
    expect(box()).toHaveValue('')
    expect(server.messages).toEqual([])
  })

  it('stays picked when a message is taken into the answer that drew it', async () => {
    server.running = true
    server.rows = [QUESTION]
    open()
    await answering()
    act(() => {
      server.frame({ type: 'token', delta: 'Here it is.' })
      server.frame({ type: 'ui', delta: PROGRAM, view: VIEW })
    })
    await press('5 min')
    expect(client.put).not.toHaveBeenCalled()

    act(() => {
      server.frame({ type: 'steered', content: 'And TCS?', message_id: 8, answer_id: 6 })
      server.frame({ type: 'token', delta: 'TCS is down.' })
    })

    await screen.findByText('TCS is down.')
    await waitFor(() => expect(picked()).toHaveAttribute('aria-checked', 'true'))
    await waitFor(() => expect(client.put.mock.calls).toEqual(KEPT), { timeout: 3000 })
  })
})
