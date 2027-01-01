/**
 * The chat page around a summary and a fresh start: while one is written
 * nothing is sent into the chat and no other chat is opened over it, and a
 * retry never takes a fresh start away.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactElement } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  type AgentMessage,
  compactionMessage,
  createAgentMessage,
} from '@/lib/agent/useAgentStream'
import { builtinBot } from '@/test/botFixtures'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import AgentChat from './AgentChat'

const send = vi.fn(async () => false)
const appendCompaction = vi.fn()
const removeCompaction = vi.fn()
const stream = { messages: [] as AgentMessage[] }

/** The model of the chat's bot; null follows the default. */
let botModel: number | null = null

/** Answers the compact call the page is waiting on. */
let written: (row: unknown) => void = () => {}
const compacted: Array<[number, unknown]> = []
const undone: Array<[number, number]> = []

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: async () => [],
  getSettings: async () => ({ data: { trading_enabled: false } }),
  listModels: async () => [
    { id: 7, is_default: true, context_window: 200_000 },
    { id: 9, is_default: false, context_window: 300_000 },
  ],
  listBots: async () => ({ bots: [], builtin: builtinBot({ model_id: botModel }), toolkits: [] }),
  listConversations: async () => [],
  getVoiceConfig: async () => ({ data: {} }),
  compactConversation: (conversationId: number, modelId: unknown) => {
    compacted.push([conversationId, modelId])
    return new Promise((resolve) => {
      written = resolve
    })
  },
  undoFreshStart: async (conversationId: number, messageId: number) => {
    undone.push([conversationId, messageId])
  },
}))

vi.mock('@/lib/agent/useAgentStream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/useAgentStream')>()),
  useAgentStream: () => ({
    messages: stream.messages,
    running: false,
    error: null,
    conversationId: 66,
    send: (...args: unknown[]) => send(...(args as [])),
    stop: vi.fn(),
    confirm: vi.fn(),
    reset: vi.fn(),
    setConversation: vi.fn(),
    appendCompaction,
    removeCompaction,
    rejoin: async () => false,
    isIdleIn: () => false,
  }),
}))

vi.mock('@/components/agent/ConversationSidebar', () => ({
  ConversationSidebar: ({ busy }: { busy: boolean }) => (
    <aside data-testid="chats">{`${busy}`}</aside>
  ),
}))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => <div /> }))
vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))

function wrap(node: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}>{node}</QueryClientProvider>)
}

const ANSWERED = [
  createAgentMessage('user', 'How is NIFTY?', { id: 'stored-1' }),
  createAgentMessage('assistant', 'Up 1%.', {
    id: 'stored-2',
    usage: { input_tokens: 1, output_tokens: 1, context_tokens: 150_000 } as never,
  }),
]

const box = () => screen.getByLabelText('Message the agent') as HTMLTextAreaElement

beforeEach(() => {
  send.mockClear()
  appendCompaction.mockClear()
  removeCompaction.mockClear()
  compacted.length = 0
  undone.length = 0
  stream.messages = ANSWERED
  botModel = null
})

describe('AgentChat context', () => {
  it("rings the last answer's share of the model's window", async () => {
    wrap(<AgentChat />)

    await waitFor(() =>
      expect(screen.getByTestId('context-ring')).toHaveAccessibleName('Context: 75% used')
    )
  })

  it("rings the window of its bot's own model, not the default's", async () => {
    botModel = 9
    wrap(<AgentChat />)

    await waitFor(() =>
      expect(screen.getByTestId('context-ring')).toHaveAccessibleName('Context: 50% used')
    )
  })

  it('takes no question and switches no chat while a summary is written', async () => {
    const user = userEvent.setup()
    wrap(<AgentChat />)

    await user.type(box(), '/compact{Enter}')

    expect(compacted).toEqual([[66, null]])
    await waitFor(() => expect(box()).toBeDisabled())
    expect(screen.getByTestId('chats')).toHaveTextContent('true')

    written({ id: 3, role: 'compaction', content: 'NIFTY was up.', notices: [], tools: [] })

    await waitFor(() => expect(appendCompaction).toHaveBeenCalledOnce())
    await waitFor(() => expect(box()).toBeEnabled())
    expect(screen.getByTestId('chats')).toHaveTextContent('false')
    expect(send).not.toHaveBeenCalled()
  })

  it('takes a fresh start back', async () => {
    const user = userEvent.setup()
    stream.messages = [...ANSWERED, compactionMessage(3, 'fresh', '')]
    wrap(<AgentChat />)

    await user.click(await screen.findByRole('button', { name: 'Undo' }))

    await waitFor(() => expect(removeCompaction).toHaveBeenCalledWith('stored-3'))
    expect(undone).toEqual([[66, 3]])
  })

  it.each<[string, AgentMessage[], number]>([
    ['the last answer', [], 1],
    ['an answer only a summary follows', [compactionMessage(3, 'manual', 'NIFTY was up.')], 1],
    ['no answer above a fresh start', [compactionMessage(3, 'fresh', '')], 0],
  ])('offers a retry on %s', async (_case, after, offered) => {
    stream.messages = [...ANSWERED, ...after]
    const user = userEvent.setup()
    wrap(<AgentChat />)

    await user.hover(await screen.findByText('Up 1%.'))

    expect(screen.queryAllByRole('button', { name: 'Try again' })).toHaveLength(offered)
  })
})
