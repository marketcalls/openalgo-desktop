/**
 * What the thread shows around its messages: what an answer used and the steps it
 * took, each only while the trader has switched it on (web #2656, #2779), and when
 * it was written.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import AgentChat from './AgentChat'

const usage = {
  type: 'usage',
  input_tokens: 1024,
  output_tokens: 180,
  total_tokens: 1204,
  cached_tokens: 0,
  reasoning_tokens: 0,
  cost_usd: 0.0123,
  billing: 'metered',
  model: 'openai/gpt-5.4',
  ttft_ms: null,
}

const setting = vi.hoisted(() => ({
  on: false,
  steps: false,
  colour: undefined as boolean | undefined,
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: async () => [],
  listModels: async () => [],
  getSettings: async () => ({
    data: {
      trading_enabled: false,
      show_usage: setting.on,
      show_tool_calls: setting.steps,
      color_user_bubbles: setting.colour,
    },
  }),
  getVoiceConfig: async () => ({ data: {} }),
  listConversations: async () => [],
  getConversation: async (id: number) => ({
    conversation: { id, title: 'Nifty outlook', surface: 'chat', running: false },
    messages: [
      {
        id: 1,
        conversation_id: id,
        role: 'user',
        content: 'Nifty?',
        tools: [],
        notices: [],
        created_at: '2025-12-13T09:49:42+00:00',
      },
      {
        id: 2,
        conversation_id: id,
        role: 'assistant',
        content: 'Range bound.',
        tools: [{ id: 'a', name: 'get_quotes', ok: true }],
        notices: [usage],
        created_at: '2025-12-13T10:09:42+00:00',
      },
    ],
    openRequests: [],
  }),
}))

vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ChatCommandLevel', () => ({ ChatCommandLevel: () => null }))
vi.mock('@/components/agent/ModelPicker', () => ({ ModelPicker: () => null }))

async function openChat() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/agent/c/42']}>
        <Routes>
          <Route path="/agent/c/:conversationId" element={<AgentChat />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  )
  expect(await screen.findByText('Range bound.')).toBeInTheDocument()
}

describe('token usage in a chat', () => {
  it('is not shown until it is switched on', async () => {
    setting.on = false
    await openChat()

    expect(screen.queryByText(/tokens|\$0\.0123|1,024 in/)).toBeNull()
  })

  it('shows under each answer and as the total of the chat once it is on', async () => {
    setting.on = true
    await openChat()

    expect(await screen.findByText('1,024 in')).toBeInTheDocument()
    // In the header, and above the message box on a narrow window.
    expect(screen.getAllByText('1,204 tokens')).toHaveLength(2)
  })
})

describe('tool steps in a chat', () => {
  it.each([
    [false, 0],
    [true, 1],
  ])('show only while they are switched on: %s', async (on, shown) => {
    setting.steps = on
    await openChat()

    await waitFor(() => expect(screen.queryAllByTestId('tool-step')).toHaveLength(shown))
  })
})

describe("the colour of the trader's messages in a chat", () => {
  it.each([
    ["the bot's", undefined, false],
    ["the theme's", false, true],
  ])('is %s', async (_whose, stored, theme) => {
    setting.colour = stored
    await openChat()

    const bubble = screen.getByTestId('user-bubble')
    await waitFor(() => expect(bubble.classList.contains('bg-primary')).toBe(theme))
  })
})

describe('when a chat was written', () => {
  it('has a time line above its first message and after a quiet spell', async () => {
    await openChat()

    expect(screen.getAllByTestId('time-stamp').map((line) => line.textContent)).toEqual([
      '13 Dec 2025 3:19 PM',
      '13 Dec 2025 3:39 PM',
    ])
  })
})
