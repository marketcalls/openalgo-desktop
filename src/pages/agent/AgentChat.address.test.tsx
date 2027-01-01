/**
 * Each chat has its own address (web #2604): a link or a reload opens the chat
 * it names, the list and New chat put it there, Back returns to the chat
 * before, and an address that cannot be opened never stays on the bar.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChatMessage, Conversation, MessageHit } from '@/api/agent'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import { builtinBot } from '@/test/botFixtures'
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
  43: { ...chat(43, 'Iron condor'), running: true },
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

/** A chat's question, as a search finds it. */
function found(id: number, messageId = id * 10): MessageHit {
  return {
    conversation_id: id,
    message_id: messageId,
    role: 'user',
    created_at: '2026-12-04T09:00:00+00:00',
    snippet: `Question in chat ${id}`,
    match_start: 0,
    match_length: 8,
    title: `Found ${id}`,
    bot_id: null,
    surface: 'chat',
  }
}

const api = vi.hoisted(() => ({
  opened: [] as number[],
  /** Every stream asked for, and what it was asked. */
  streams: [] as Array<{ path: string; body: Record<string, unknown> }>,
  replies: [] as AgentFrame[],
  /** A chat whose read waits until the test lets it answer. */
  held: null as null | { id: number; release: Promise<void> },
  /** Holds the truncation an edit or a retry begins with. */
  truncating: null as null | Promise<void>,
  /** Holds every stream open once its frames are out. */
  streaming: null as null | Promise<void>,
  /** Which read of a chat fails, counted from 1. */
  unreadAt: 0,
}))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async (request: AgentStreamRequest) => {
    api.streams.push({ path: request.path, body: request.body as Record<string, unknown> })
    for (const frame of api.replies) request.onFrame(frame)
    await api.streaming
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: async () => [],
  listModels: async () => [],
  listBots: async () => ({ bots: [], builtin: builtinBot(), toolkits: [] }),
  getSettings: async () => ({ data: { trading_enabled: false } }),
  getVoiceConfig: async () => ({ data: {} }),
  listConversations: async () => Object.values(stored),
  searchMessages: async () => [found(42), found(41), { ...found(41, 405), title: 'Older 41' }],
  truncateConversation: async () => {
    await api.truncating
    return { removed: 2, runs_forgotten: 1 }
  },
  getConversation: async (id: number) => {
    api.opened.push(id)
    if (api.held?.id === id) await api.held.release
    const row = stored[id]
    if (!row) throw { response: { data: { message: 'Conversation not found' } } }
    const read = api.opened.filter((opened) => opened === id).length
    if (api.unreadAt === read) throw new Error('offline')
    // An answer still being written is in no stored row yet.
    const messages = row.running && read === 1 ? turns(id).slice(0, 1) : turns(id)
    return {
      conversation: { ...row, running: row.running && read === 1 },
      messages,
      openRequests: [],
    }
  },
}))

vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ChatCommandLevel', () => ({ ChatCommandLevel: () => null }))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => null }))

beforeEach(() => {
  window.localStorage.setItem('oa-agent-sidebar-collapsed', '0')
  api.opened.length = 0
  api.streams.length = 0
  api.unreadAt = 0
  api.streaming = null
  api.truncating = null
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
    expect(await screen.findByText('Ask OpenAlgo')).toBeInTheDocument()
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

describe('AgentChat with an answer still running', () => {
  const start = {
    type: 'start',
    run_id: 'run-43',
    session_id: 'session-43',
    conversation_id: 43,
    user_message_id: 430,
  } as AgentFrame

  it('follows the answer a chat opened by its address is still writing', async () => {
    api.replies = [start, { type: 'token', delta: 'Still pricing the legs.' }]
    renderAt('/agent/c/43')

    expect(await screen.findByText('Still pricing the legs.')).toBeInTheDocument()
    expect(screen.getByText('Question in chat 43')).toBeInTheDocument()
    expect(api.streams).toEqual([{ path: '/conversations/43/live', body: { after: 0 } }])
  })

  it('reads the chat again when its answer ended before the page could follow it', async () => {
    renderAt('/agent/c/43')

    expect(await screen.findByText('Answer in chat 43')).toBeInTheDocument()
    expect(api.opened).toEqual([43, 43])
    expect(api.streams.map((stream) => stream.path)).toEqual(['/conversations/43/live'])
  })

  it('says so when that second read fails, and keeps the question', async () => {
    api.unreadAt = 2
    renderAt('/agent/c/43')

    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(screen.getByText('Question in chat 43')).toBeInTheDocument()
  })

  it('opens another chat, or a new one, while an answer is being written', async () => {
    let end = () => {}
    api.streaming = new Promise<void>((resolve) => {
      end = resolve
    })
    api.replies = [start, { type: 'token', delta: 'Still pricing the legs.' }]
    const user = userEvent.setup()
    renderAt('/agent/c/43')
    await screen.findByText('Still pricing the legs.')
    expect(screen.getByRole('button', { name: 'Stop the running turn' })).toBeInTheDocument()

    await user.click(await screen.findByRole('button', { name: /^Weekly straddle/ }))
    expect(await screen.findByText('Answer in chat 42')).toBeInTheDocument()
    expect(screen.queryByText('Still pricing the legs.')).toBeNull()

    await user.click(screen.getByRole('button', { name: 'New chat' }))
    expect(await screen.findByText('Ask OpenAlgo')).toBeInTheDocument()
    end()
  })
})

describe('AgentChat asking a question again', () => {
  it('holds the list while the old answer is taken back, and never pulls the trader back', async () => {
    let taken = () => {}
    api.truncating = new Promise<void>((resolve) => {
      taken = resolve
    })
    const user = userEvent.setup()
    renderAt('/agent/c/41', '/agent/c/42')
    await user.hover(await screen.findByText('Answer in chat 42'))
    await user.click(await screen.findByRole('button', { name: 'Try again' }))
    expect(screen.getByRole('button', { name: 'New chat' })).toBeDisabled()

    await user.click(screen.getByRole('button', { name: 'Browser back' }))
    await screen.findByText('Answer in chat 41')
    taken()

    await waitFor(() => expect(screen.getByRole('button', { name: 'New chat' })).toBeEnabled())
    expect(screen.getByText('Answer in chat 41')).toBeInTheDocument()
    expect(api.streams).toEqual([])
  })
})

describe('a message found by a search', () => {
  /** The ids of the messages brought into view, in order. */
  let shown: Array<string | undefined> = []
  const search = async (row: string) => {
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search chats' }), 'question')
    await userEvent.click(await screen.findByRole('button', { name: new RegExp(`^${row}`) }))
  }

  beforeEach(() => {
    shown = []
    vi.spyOn(window.HTMLElement.prototype, 'scrollIntoView').mockImplementation(function (
      this: HTMLElement
    ) {
      shown.push(this.dataset.messageId)
    })
  })
  afterEach(() => vi.restoreAllMocks())

  it('opens its chat, at its address, with the message in view', async () => {
    renderAt('/agent/c/41')
    await screen.findByText('Answer in chat 41')

    await search('Found 42')

    expect(await screen.findByText('Answer in chat 42')).toBeInTheDocument()
    await waitFor(() => expect(address()).toHaveTextContent('/agent/c/42'))
    await waitFor(() => expect(shown).toEqual(['stored-420']))
  })

  it('is brought into view in the chat on screen, which is not read again', async () => {
    renderAt('/agent', '/agent/c/41')
    await screen.findByText('Answer in chat 41')

    await search('Found 41')

    await waitFor(() => expect(shown).toEqual(['stored-410']))
    expect(api.opened).toEqual([41])
    await userEvent.click(screen.getByRole('button', { name: 'Browser back' }))
    await waitFor(() => expect(address()).toHaveTextContent(/^\/agent$/))
  })

  it('has the chat on screen read again when the page does not have it', async () => {
    renderAt('/agent/c/41')
    await screen.findByText('Answer in chat 41')

    await search('Older 41')

    await waitFor(() => expect(api.opened).toEqual([41, 41]))
    expect(await screen.findByText('Answer in chat 41')).toBeInTheDocument()
  })
})
