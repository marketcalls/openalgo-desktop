/**
 * What an answer used shows in a chat only while the trader has switched it on
 * (web #2656). It is off until then.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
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

const setting = vi.hoisted(() => ({ on: false }))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => [],
  getSettings: async () => ({ data: { trading_enabled: false, show_usage: setting.on } }),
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
      },
      {
        id: 2,
        conversation_id: id,
        role: 'assistant',
        content: 'Range bound.',
        tools: [],
        notices: [usage],
      },
    ],
    openRequests: [],
  }),
}))

vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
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
