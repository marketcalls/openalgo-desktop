import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { QueuedMessage } from '@/api/agent'
import type { FollowUpPayload } from '@/api/agentFollowUps'
import { act, renderHook, waitFor } from '@/test/test-utils'
import { subscribeComposerPrefill } from './composer'
import { type AgentMessage, createAgentMessage } from './useAgentStream'
import { type UseFollowUpsOptions, useFollowUps } from './useFollowUps'

const sent = vi.hoisted(() => ({ payloads: [] as unknown[], deleted: [] as number[] }))

vi.mock('@/components/socket/SocketProvider', async () => {
  const { testSocket } = await import('@/test/fakeSocket')
  return { useSocketContext: () => ({ socket: testSocket, playAlertSound: () => {} }) }
})

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: vi.fn(async () => []),
  deleteQueued: vi.fn(async (_chat: number, id: number) => {
    sent.deleted.push(id)
    return []
  }),
}))

vi.mock('@/api/agentFollowUps', () => ({
  sendFollowUp: async (_chat: number, payload: FollowUpPayload) => {
    sent.payloads.push(payload)
    return { queue: [], action: 'steer', held: null, started: false }
  },
}))

const ANSWERING: AgentMessage[] = [
  createAgentMessage('user', 'Check the NIFTY breakout'),
  createAgentMessage('assistant', '', { streaming: true }),
]

function renderFollowUps(overrides: Partial<UseFollowUpsOptions> = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const options: UseFollowUpsOptions = {
    conversationId: 7,
    running: true,
    messages: ANSWERING,
    reopen: vi.fn(),
    tradingEnabled: true,
    effort: 'off',
    followUpDefault: 'steer',
    ...overrides,
  }
  return renderHook(() => useFollowUps(options), { wrapper }).result
}

beforeEach(() => {
  sent.payloads = []
  sent.deleted = []
})

describe('useFollowUps', () => {
  it('steers a typed answer, never a spoken one or one that waits on an approval', () => {
    expect(renderFollowUps().current.steers).toBe(true)
    expect(renderFollowUps({ spoken: true }).current.steers).toBe(false)
    const pending = { runId: 'r', sessionId: 's', requirements: [], paper: false }
    const messages = [ANSWERING[0], createAgentMessage('assistant', '', { pending })]
    const paused = renderFollowUps({ messages }).current
    expect([paused.steers, paused.waitsOnCard]).toEqual([false, true])
  })

  it('takes no message while a new chat has no address yet', () => {
    expect(renderFollowUps({ conversationId: null }).current.onFollowUp).toBeUndefined()
  })

  it('sends the switches of this moment, and the chart beside the trading panel', async () => {
    const chart = { symbol: 'SBIN', exchange: 'NSE', interval: '5m' }
    const result = renderFollowUps({
      effort: 'low',
      surface: 'chart',
      getChartContext: () => chart,
    })

    act(() =>
      result.current.onFollowUp?.('And now?', { attachments: [], webSearch: false }, 'queue')
    )

    await waitFor(() => expect(sent.payloads).toHaveLength(1))
    expect(sent.payloads[0]).toEqual({
      message: 'And now?',
      follow_up: 'queue',
      web_search: false,
      trading_enabled: true,
      reasoning_effort: 'low',
      surface: 'chart',
      chart_context: chart,
    })
  })

  it('puts a waiting message back into the box once the server has let go of it', async () => {
    const prefilled: string[] = []
    const unsubscribe = subscribeComposerPrefill((text) => prefilled.push(text), true)
    const result = renderFollowUps()

    act(() => result.current.onEdit({ id: 4, content: 'And INFY?' } as QueuedMessage))

    await waitFor(() => expect(prefilled).toEqual(['And INFY?']))
    expect(sent.deleted).toEqual([4])
    unsubscribe()
  })
})
