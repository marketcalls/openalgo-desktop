/**
 * Each chat has its own address (web #2604): a link or a reload opens the chat
 * it names, the list and New chat put it there, Back returns to the chat
 * before, and an address that cannot be opened never stays on the bar.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChatMessage, Conversation } from '@/api/agent'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import AgentChat from './AgentChat'

function chat(id: number, title: string): Conversation {
  return {
    id,
    user_id: 'trader',
    title,
    surface: 'chat',
    agno_session_id: null,
    created_at: '2026-12-04T09:00:00+00:00',
    updated_at: '2026-12-04T09:05:00+00:00',
  }
}

const stored: Record<number, Conversation> = {
  41: chat(41, 'Nifty outlook'),
  42: chat(42, 'Weekly straddle'),
}

function turns(id: number): ChatMessage[] {
  const row = { conversation_id: id, tools: [], notices: [] }
  return [
    {
      ...row,
      id: id * 10,
      role: 'user',
      content: `Question in chat ${id}`,
      created_at: '2026-12-04T09:00:00+00:00',
    },
    {
      ...row,
      id: id * 10 + 1,
      role: 'assistant',
      content: `Answer in chat ${id}`,
      created_at: '2026-12-04T09:00:05+00:00',
    },
  ]
}

const api = vi.hoisted(() => ({
  opened: [] as number[],
  replies: [] as AgentFrame[],
  /** A chat whose read waits until the test lets it answer. */
  held: null as null | { id: number; release: Promise<void> },
}))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async (request: AgentStreamRequest) => {
    for (const frame of api.replies) request.onFrame(frame)
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => [],
  getSettings: async () => ({ data: { trading_enabled: false } }),
  getVoiceConfig: async () => ({ data: {} }),
  listConversations: async () => Object.values(stored),
  getConversation: async (id: number) => {
    api.opened.push(id)
    if (api.held?.id === id) await api.held.release
    const row = stored[id]
    if (!row) throw { response: { data: { message: 'Conversation not found' } } }
    return { conversation: row, messages: turns(id) }
  },
}))

vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => null }))

beforeEach(() => {
  window.localStorage.setItem('oa-agent-sidebar-collapsed', '0')
  api.opened.length = 0
  api.replies = []
  api.held = null
})

function Address() {
  const location = useLocation()
  const navigate = useNavigate()
  return (
    <>
      <output aria-label="Address">{`${location.pathname}${location.search}`}</output>
      <button type="button" onClick={() => navigate(-1)}>
        Browser back
      </button>
    </>
  )
}

function renderAt(...paths: string[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={paths} initialIndex={paths.length - 1}>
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

describe('AgentChat addresses', () => {
  it('opens the chat a link or a reload names', async () => {
    renderAt('/agent/c/42')

    expect(await screen.findByText('Answer in chat 42')).toBeInTheDocument()
    expect(api.opened).toEqual([42])
    expect(address()).toHaveTextContent('/agent/c/42')
  })

  it('takes a new chat into the address with its first answer, and reads nothing again', async () => {
    api.replies = [
      { type: 'start', run_id: 'run-1', session_id: 's-1', conversation_id: 50 } as AgentFrame,
      { type: 'token', delta: 'Straddle premium is rich.' },
      { type: 'done', reason: 'stop' },
    ]
    const user = userEvent.setup()
    renderAt('/agent')

    await user.type(await screen.findByLabelText('Message the agent'), 'Price it{Enter}')

    expect(await screen.findByText('Straddle premium is rich.')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/50'))
    expect(api.opened).toEqual([])
    expect(screen.getByText('Straddle premium is rich.')).toBeInTheDocument()
  })

  it('puts a chat opened from the list in the address, and New chat takes it out', async () => {
    const user = userEvent.setup()
    renderAt('/agent')

    await user.click(await screen.findByRole('button', { name: /^Nifty outlook/ }))
    expect(await screen.findByText('Answer in chat 41')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/41'))
    expect(api.opened).toEqual([41])

    await user.click(screen.getByRole('button', { name: 'New chat' }))
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent$/))
    expect(screen.queryByText('Answer in chat 41')).toBeNull()
  })

  it('goes back to the chat before, and to a new chat before that', async () => {
    const user = userEvent.setup()
    renderAt('/agent', '/agent/c/41')
    await screen.findByText('Answer in chat 41')

    await user.click(await screen.findByRole('button', { name: /^Weekly straddle/ }))
    await screen.findByText('Answer in chat 42')

    await user.click(screen.getByRole('button', { name: 'Browser back' }))
    expect(await screen.findByText('Answer in chat 41')).toBeInTheDocument()
    expect(address()).toHaveTextContent('/agent/c/41')

    await user.click(screen.getByRole('button', { name: 'Browser back' }))
    expect(await screen.findByText('Ask the agent')).toBeInTheDocument()
    expect(address()).toHaveTextContent(/^\/agent$/)
  })

  it('says so when a linked chat cannot be opened, and leaves the address on what is shown', async () => {
    renderAt('/agent/c/99')

    const alert = await screen.findByRole('alert')
    expect(within(alert).getByText('Conversation not found')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent$/))
  })

  it('never shows a chat that finished loading after its address was left', async () => {
    let release = () => {}
    api.held = {
      id: 42,
      release: new Promise<void>((resolve) => {
        release = resolve
      }),
    }
    const user = userEvent.setup()
    renderAt('/agent/c/41', '/agent/c/42')
    await waitFor(() => expect(api.opened).toEqual([42]))

    await user.click(screen.getByRole('button', { name: 'Browser back' }))
    expect(await screen.findByText('Answer in chat 41')).toBeInTheDocument()
    release()
    await new Promise((resolve) => setTimeout(resolve, 20))

    expect(screen.queryByText('Answer in chat 42')).toBeNull()
    expect(screen.getByText('Answer in chat 41')).toBeInTheDocument()
  })
})
