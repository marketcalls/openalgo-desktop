import { QueryClient, QueryClientProvider, useQueries } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { agentQueryKeys } from '@/api/agent'
import { routineKeys } from '@/api/agentRoutines'
import { testSocket as socket } from '@/test/fakeSocket'
import { useChatStep } from './liveStatus'
import { useAgentEvents } from './pageEvents'

vi.mock('@/components/socket/SocketProvider', async () => {
  const { testSocket } = await import('@/test/fakeSocket')
  return { useSocketContext: () => ({ socket: testSocket, playAlertSound: () => {} }) }
})

const KEYS = {
  list: agentQueryKeys.conversations({ surface: 'chat' }),
  otherList: agentQueryKeys.conversations({ surface: ['chat', 'voice'] }),
  open: agentQueryKeys.conversation(7),
  chatgpt: agentQueryKeys.chatgpt(),
  models: agentQueryKeys.models(),
  settings: agentQueryKeys.settings(),
  waiting: agentQueryKeys.queue(7),
  waitingElsewhere: agentQueryKeys.queue(8),
  bots: agentQueryKeys.bots(),
  checkBacks: agentQueryKeys.checkBacks(7),
  checkBacksElsewhere: agentQueryKeys.checkBacks(8),
  watches: agentQueryKeys.watches(7),
  watchesElsewhere: agentQueryKeys.watches(8),
  inbox: agentQueryKeys.inbox(),
  channels: agentQueryKeys.channels(),
  botChanges: agentQueryKeys.botChanges(3),
  routines: routineKeys.of('all'),
  builtinRoutines: routineKeys.of('builtin'),
}

function mountAll() {
  const reads: Record<string, number> = {}
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const view = renderHook(
    () => {
      useAgentEvents()
      useQueries({
        queries: Object.entries(KEYS).map(([name, queryKey]) => ({
          queryKey,
          queryFn: () => {
            reads[name] = (reads[name] ?? 0) + 1
            return reads[name]
          },
        })),
      })
    },
    { wrapper }
  )
  return { reads, view }
}

beforeEach(() => socket.reset())

describe('useAgentEvents', () => {
  it('reads the chat lists again when a turn starts or ends, leaving the open chat alone', async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.list).toBe(1))

    socket.push('agent_conversations', { conversation_id: 7, running: false })

    await waitFor(() => expect(reads).toMatchObject({ list: 2, otherList: 2 }))
    expect(reads).toMatchObject({ open: 1, models: 1, settings: 1, chatgpt: 1, bots: 1 })
  })

  it('reads the bots and the history of their settings again when a bot changes, and no chat', async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.bots).toBe(1))

    socket.push('agent_bots', {})

    await waitFor(() => expect(reads).toMatchObject({ bots: 2, botChanges: 2 }))
    expect(reads).toMatchObject({ list: 1, open: 1, models: 1 })
  })

  it('reads the Inbox again when a line reaches it, and no chat', async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.inbox).toBe(1))

    socket.push('agent_inbox', {})

    await waitFor(() => expect(reads.inbox).toBe(2))
    expect(reads).toMatchObject({ list: 1, open: 1, bots: 1 })
  })

  it("reads every bot's automations again when one changes, and no chat", async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.routines).toBe(1))

    socket.push('agent_routines', {})

    await waitFor(() => expect(reads).toMatchObject({ routines: 2, builtinRoutines: 2 }))
    expect(reads).toMatchObject({ list: 1, open: 1, bots: 1 })
  })

  it('reads the chat apps again when one is paired or unpaired, and nothing else', async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.channels).toBe(1))

    socket.push('agent_channels', {})

    await waitFor(() => expect(reads.channels).toBe(2))
    expect(reads).toMatchObject({ inbox: 1, bots: 1, list: 1 })
  })

  it("reads a chat's check-backs again when one changes, and no other chat's", async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.checkBacks).toBe(1))

    socket.push('agent_check_backs', { conversation_id: 7 })

    await waitFor(() => expect(reads.checkBacks).toBe(2))
    expect(reads).toMatchObject({ checkBacksElsewhere: 1, list: 1, open: 1 })
  })

  it("reads a chat's watches again when one changes, and no other chat's", async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.watches).toBe(1))

    socket.push('agent_watches', { conversation_id: 7 })

    await waitFor(() => expect(reads.watches).toBe(2))
    expect(reads).toMatchObject({ watchesElsewhere: 1, checkBacks: 1, list: 1, open: 1 })
  })

  it("reads a chat's waiting messages again when they change, and the lists that count them", async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.waiting).toBe(1))

    socket.push('agent_queue', { conversation_id: 7 })

    await waitFor(() => expect(reads).toMatchObject({ waiting: 2, list: 2, otherList: 2 }))
    expect(reads).toMatchObject({ waitingElsewhere: 1, open: 1, settings: 1 })
  })

  it('reads every agent route again each time the socket connects, the first time too', async () => {
    const { reads } = mountAll()
    await waitFor(() => expect(reads.open).toBe(1))

    socket.connect()

    await waitFor(() =>
      expect(reads).toEqual({
        list: 2,
        otherList: 2,
        open: 2,
        chatgpt: 2,
        models: 2,
        settings: 2,
        waiting: 2,
        waitingElsewhere: 2,
        bots: 2,
        checkBacks: 2,
        checkBacksElsewhere: 2,
        watches: 2,
        watchesElsewhere: 2,
        inbox: 2,
        channels: 2,
        botChanges: 2,
        routines: 2,
        builtinRoutines: 2,
      })
    )
  })

  it("keeps a chat's step for its row in the list, until its turn ends", async () => {
    mountAll()
    const row = renderHook(() => useChatStep(7))

    socket.push('agent_status', { conversation_id: 7, step: 'prices' })
    socket.push('agent_status', { conversation_id: 7, step: 'get_quotes' })
    await waitFor(() => expect(row.result.current).toBe('prices'))

    socket.push('agent_conversations', { conversation_id: 7, running: false })
    await waitFor(() => expect(row.result.current).toBeNull())
  })

  it('stops listening when the page goes', () => {
    const { view } = mountAll()
    expect(socket.listeners()).toBe(10)

    view.unmount()

    expect(socket.listeners()).toBe(0)
  })
})
