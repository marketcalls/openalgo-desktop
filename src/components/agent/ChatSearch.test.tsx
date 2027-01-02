import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { MessageHit } from '@/api/agent'
import { render, screen } from '@/test/test-utils'
import { MessageSearchResults } from './ChatSearch'

const api = vi.hoisted(() => ({ hits: [] as MessageHit[], fails: false }))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  searchMessages: async () => {
    if (api.fails) throw { response: { data: { message: 'Search is down' } } }
    return api.hits
  },
}))

beforeEach(() => {
  api.hits = []
  api.fails = false
})

function renderResults() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MessageSearchResults
        query="nifty"
        surface="chat"
        busy={false}
        botName={() => 'OpenAlgo'}
        onOpen={vi.fn()}
      />
    </QueryClientProvider>
  )
}

describe('MessageSearchResults', () => {
  it('says when nothing contains the text', async () => {
    renderResults()

    expect(await screen.findByText('No messages contain "nifty"')).toBeInTheDocument()
  })

  it('tags what was said beside the chart on the Charts page', async () => {
    const hit = (message_id: number, title: string, opened_on: MessageHit['opened_on']) => ({
      conversation_id: message_id,
      message_id,
      role: 'user' as const,
      created_at: '2026-12-04T09:00:00Z',
      snippet: 'nifty levels',
      match_start: 0,
      match_length: 5,
      title,
      bot_id: null,
      surface: 'chat' as const,
      opened_on,
    })
    api.hits = [hit(1, 'Beside', 'trading'), hit(2, 'Typed', null)]
    renderResults()

    const beside = await screen.findByRole('button', { name: /^Beside/ })
    expect(beside).toHaveTextContent('Charts')
    expect(screen.getByRole('button', { name: /^Typed/ })).not.toHaveTextContent('Charts')
  })

  it('says when the search failed, and not that nothing was found', async () => {
    api.fails = true
    renderResults()

    expect(await screen.findByRole('alert')).toHaveTextContent('Search is down')
    expect(screen.queryByText(/No messages contain/)).toBeNull()
  })
})
