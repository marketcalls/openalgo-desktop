/**
 * Messages sent while a chat answers, on the chat page: what Enter sends, a
 * question for a chat another window asked something, and the next turn the
 * server starts from the waiting ones.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChatMessage, QueuedMessage } from '@/api/agent'
import type { FollowUpPayload } from '@/api/agentFollowUps'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import AgentChat from './AgentChat'

const CHAT = 41

const server = vi.hoisted(() => ({
  rows: [] as ChatMessage[],
  running: false,
  waiting: [] as QueuedMessage[],
  sent: [] as unknown[],
  steered: [] as Array<[number, boolean]>,
  /** The question went among the waiting messages (202). */
  kept: false,
  asked: [] as string[],
  frames: [] as AgentFrame[],
  /** Ends the stream that is open. */
  end: () => {},
}))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async ({ path, onFrame }: AgentStreamRequest) => {
    server.asked.push(path)
    if (path === '/chat/stream' && server.kept) return true
    for (const frame of server.frames) onFrame(frame)
    await new Promise<void>((resolve) => {
      server.end = resolve
    })
    return false
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => [],
  getSettings: async () => ({ data: { trading_enabled: true, follow_up_default: 'steer' } }),
  getVoiceConfig: async () => ({ data: {} }),
  listQueued: async () => server.waiting,
  getConversation: async (id: number) => ({
    conversation: { id, title: 'Nifty', surface: 'chat', running: server.running },
    messages: server.rows,
    openRequests: [],
  }),
}))

vi.mock('@/api/agentFollowUps', () => ({
  sendFollowUp: async (_id: number, payload: FollowUpPayload) => {
    server.sent.push(payload)
    server.waiting = [...server.waiting, { ...waits(91, payload.message), steering: true }]
    return { queue: server.waiting, action: 'steer', held: null, started: false }
  },
  steerWaiting: async (_id: number, queuedId: number, all: boolean) => {
    server.steered.push([queuedId, all])
    return { steered: false, held: null, started: true, data: [] }
  },
}))

vi.mock('@/components/agent/ConversationSidebar', () => ({ ConversationSidebar: () => null }))
vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => null }))

function waits(id: number, content: string, extra: Partial<QueuedMessage> = {}): QueuedMessage {
  return { id, conversation_id: CHAT, content, created_at: '2026-12-06T10:00:00', ...extra }
}

function row(id: number, role: ChatMessage['role'], content: string): ChatMessage {
  const at = '2026-12-06T10:00:00'
  return { id, conversation_id: CHAT, role, content, tools: [], notices: [], created_at: at }
}

const ANSWERED = [row(5, 'user', 'How is NIFTY?'), row(6, 'assistant', 'NIFTY is up.')]

function open() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[`/agent/c/${CHAT}`]}>
        <Routes>
          <Route path="/agent/c/:conversationId" element={<AgentChat />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

const box = () => screen.getByLabelText('Message the agent')
const list = () => screen.findByRole('list', { name: 'Queued messages' })

beforeEach(() => {
  server.rows = ANSWERED
  server.running = false
  server.waiting = []
  server.sent = []
  server.steered = []
  server.kept = false
  server.asked = []
  server.frames = []
})

describe('a message sent while the chat answers', () => {
  it('goes into the answer on Enter, with the switches of the chat', async () => {
    server.rows = ANSWERED.slice(0, 1)
    server.running = true
    open()
    await screen.findByRole('button', { name: 'Stop the running turn' })
    expect(box()).toHaveAttribute('placeholder', expect.stringMatching(/^OpenAlgo is working/))

    await userEvent.type(box(), 'And BANKNIFTY?{Enter}')

    await waitFor(() => expect(server.sent).toHaveLength(1))
    expect(server.sent[0]).toEqual({
      message: 'And BANKNIFTY?',
      follow_up: 'steer',
      trading_enabled: true,
      reasoning_effort: null,
      surface: 'chat',
    })
    expect(within(await list()).getByText('Steering')).toBeInTheDocument()
    expect(server.asked).toEqual([`/conversations/${CHAT}/live`])
  })

  it('shows the answer the server writes to it once the one on screen ends', async () => {
    server.rows = ANSWERED.slice(0, 1)
    server.running = true
    server.waiting = [waits(1, 'And BANKNIFTY?')]
    open()
    await list()
    server.rows = [...ANSWERED, row(7, 'user', 'And BANKNIFTY?')]
    server.frames = [{ type: 'token', delta: 'BANKNIFTY is down.' }]
    server.waiting = []

    await act(async () => server.end())

    expect(await screen.findByText('BANKNIFTY is down.')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('list', { name: 'Queued messages' })).toBeNull())
  })
})

describe('a question for a chat another window is answering in', () => {
  it('is not shown as asked: it waits, and the running answer is on screen', async () => {
    open()
    await screen.findByText('NIFTY is up.')
    server.kept = true
    server.running = true
    server.rows = [...ANSWERED, row(7, 'user', 'Asked elsewhere')]
    server.waiting = [waits(1, 'And INFY?')]

    await userEvent.type(box(), 'And INFY?{Enter}')

    expect(await screen.findByText('Asked elsewhere')).toBeInTheDocument()
    expect(within(await list()).getByText('And INFY?')).toBeInTheDocument()
    expect(screen.getAllByText('And INFY?')).toHaveLength(1)
    expect(server.asked).toEqual(['/chat/stream', `/conversations/${CHAT}/live`])
  })
})

describe('a message left from before a sign-out', () => {
  it('goes only when the trader sends it', async () => {
    server.waiting = [waits(4, 'Buy one lot', { waits_for_you: true })]
    open()
    await list()
    expect(server.steered).toEqual([])

    await userEvent.click(screen.getByRole('button', { name: 'Send now' }))

    await waitFor(() => expect(server.steered).toEqual([[4, true]]))
  })
})
