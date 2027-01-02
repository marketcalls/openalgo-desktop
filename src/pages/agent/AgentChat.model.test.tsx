/**
 * The model a chat runs on (web #2683). A chat keeps the one it started on or
 * was moved to; a new chat follows the default, or the model last picked while
 * none is the default.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentModel, Conversation } from '@/api/agent'
import type { AgentFrame, AgentStreamRequest } from '@/lib/agent/stream'
import { MODEL_CHOICE_KEY } from '@/lib/agent/useModelChoice'
import { builtinBot } from '@/test/botFixtures'
import { modelOfThisAi } from '@/test/modelMenu'
import AgentChat from './AgentChat'

function modelRow(id: number, name: string, isDefault = false): AgentModel {
  return {
    id,
    provider_kind: 'openai',
    model_name: name,
    display_name: name,
    base_url: null,
    enabled: true,
    is_default: isDefault,
    supports_reasoning: false,
    default_reasoning_effort: 'off',
    supports_vision: false,
    tools_unreliable: false,
    last_tested_at: null,
    last_test_ok: true,
    last_test_error: null,
    has_api_key: true,
    api_key_fingerprint: null,
  } as AgentModel
}

const luna = modelRow(1, 'Luna', true)
const sol = modelRow(2, 'Sol')
const terra = modelRow(4, 'Terra')

function chat(id: number, title: string, modelId: number | null): Conversation {
  return {
    id,
    user_id: 'trader',
    title,
    surface: 'chat',
    agno_session_id: null,
    bot_id: null,
    model_id: modelId,
    created_at: '2026-12-11T03:50:00+00:00',
    updated_at: '2026-12-11T03:50:00+00:00',
  }
}

const api = vi.hoisted(() => ({
  models: [] as unknown[],
  chats: [] as unknown[],
  sent: [] as Array<Record<string, unknown>>,
  moves: [] as Array<[number, number | null]>,
  /** What a move waits for, and how it ends. */
  move: async () => {},
}))

vi.mock('@/lib/agent/stream', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/agent/stream')>()),
  streamAgentFrames: async (request: AgentStreamRequest) => {
    const asked = request.body as Record<string, unknown>
    api.sent.push(asked)
    const frames: AgentFrame[] = [
      {
        type: 'start',
        run_id: 'run-1',
        session_id: 'session-1',
        conversation_id: Number(asked.conversation_id ?? 50),
      },
      { type: 'token', delta: 'Done.' },
      { type: 'done', reason: 'stop' },
    ]
    for (const frame of frames) request.onFrame(frame)
  },
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listQueued: async () => [],
  listModels: async () => api.models,
  listModelCatalog: async () => [],
  listBots: async () => ({ bots: [], builtin: builtinBot(), toolkits: [] }),
  getSettings: async () => ({ data: { trading_enabled: false } }),
  getVoiceConfig: async () => ({ data: {} }),
  listConversations: async () => api.chats,
  getConversation: async (id: number) => ({
    conversation: (api.chats as Conversation[]).find((row) => row.id === id),
    messages: [],
    openRequests: [],
  }),
  setConversationModel: async (id: number, modelId: number | null) => {
    api.moves.push([id, modelId])
    await api.move()
    return { ...(api.chats as Conversation[])[0], id, model_id: modelId }
  },
}))

vi.mock('@/components/agent/VoiceButton', () => ({ VoiceButton: () => null }))
vi.mock('@/components/agent/ChatCommandLevel', () => ({ ChatCommandLevel: () => null }))

function open(path = '/agent') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/agent" element={<AgentChat />} />
          <Route path="/agent/c/:conversationId" element={<AgentChat />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

const picker = (name: string) => screen.findByRole('button', { name: new RegExp(`^Model ${name}`) })

async function pick(shown: string, row: RegExp) {
  await userEvent.click(await picker(shown))
  await userEvent.click(await modelOfThisAi(row))
}

async function ask(words: string) {
  const asked = api.sent.length
  await userEvent.type(screen.getByLabelText('Message the agent'), `${words}{Enter}`)
  await waitFor(() => expect(api.sent).toHaveLength(asked + 1))
  await waitFor(() => expect(screen.getAllByText('Done.').length).toBeGreaterThan(0))
}

const named = () => api.sent.map((body) => body.model_id ?? null)

beforeEach(() => {
  api.models = [luna, sol, terra]
  api.chats = [chat(41, 'On Sol', sol.id), chat(42, 'On the default', null)]
  api.sent.length = 0
  api.moves.length = 0
  api.move = async () => {}
  localStorage.clear()
})

describe('AgentChat with a default model', () => {
  it('follows the default in a new chat, whatever was picked last', async () => {
    localStorage.setItem(MODEL_CHOICE_KEY, String(sol.id))
    open()

    await picker('Luna')
    await ask('hello')
    expect(named()).toEqual([null])
  })

  it('keeps the model picked for a new chat in that chat only', async () => {
    open()
    await pick('Luna', /^Sol/)
    await ask('hello')
    await ask('again')
    expect(named()).toEqual([sol.id, sol.id])
    expect(api.moves).toEqual([])

    await userEvent.click(screen.getByRole('button', { name: 'New chat' }))
    await picker('Luna')
    await ask('afresh')
    expect(named()).toEqual([sol.id, sol.id, null])
  })

  it('opens each chat on its own model', async () => {
    open('/agent/c/41')
    await picker('Sol')
    await ask('hello')
    await userEvent.click(await screen.findByRole('button', { name: /^On the default/ }))
    await picker('Luna')
    await ask('and here')
    expect(named()).toEqual([sol.id, null])
  })

  it('moves a stored chat to another model, and back to the default', async () => {
    open('/agent/c/41')
    await pick('Sol', /^Terra/)
    await picker('Terra')
    await ask('hello')

    await userEvent.click(await picker('Terra'))
    await userEvent.click(
      await screen.findByRole('menuitemradio', { name: /^Use OpenAlgo's model/ })
    )
    await picker('Luna')
    await ask('again')

    expect(api.moves).toEqual([
      [41, terra.id],
      [41, null],
    ])
    expect(named()).toEqual([terra.id, null])
  })

  it('keeps the model and says why when a chat could not be moved', async () => {
    api.move = async () => {
      throw { response: { data: { message: 'model_id names no enabled model' } } }
    }
    open('/agent/c/41')
    await pick('Sol', /^Terra/)
    expect(await screen.findByText('model_id names no enabled model')).toBeInTheDocument()
    await picker('Sol')

    await userEvent.click(await screen.findByRole('button', { name: /^On the default/ }))
    await picker('Luna')
    expect(screen.queryByText('model_id names no enabled model')).not.toBeInTheDocument()
  })

  it('leaves the chat opened meanwhile on its own model', async () => {
    let moved = () => {}
    const landing = new Promise<void>((resolve) => {
      moved = resolve
    })
    api.move = () => landing
    open('/agent/c/41')
    await pick('Sol', /^Terra/)
    expect(await picker('Sol')).toBeDisabled()
    await userEvent.click(await screen.findByRole('button', { name: /^On the default/ }))
    await act(async () => moved())

    await waitFor(async () => expect(await picker('Luna')).toBeEnabled())
  })
})

describe('AgentChat with no default model', () => {
  beforeEach(() => {
    api.models = [sol, terra]
  })

  it('starts each new chat on the model last picked, and sends it', async () => {
    open()
    await pick('Select a model', /^Terra/)
    await ask('hello')

    await userEvent.click(screen.getByRole('button', { name: 'New chat' }))
    await picker('Terra')
    await ask('again')
    expect(named()).toEqual([terra.id, terra.id])
  })

  it('remembers the pick after the page is opened again', async () => {
    localStorage.setItem(MODEL_CHOICE_KEY, String(sol.id))
    open()

    await picker('Sol')
    await ask('hello')
    expect(named()).toEqual([sol.id])
  })

  it('keeps the model a chat started on when another tab picks another', async () => {
    localStorage.setItem(MODEL_CHOICE_KEY, String(terra.id))
    open()
    await picker('Terra')
    await ask('hello')

    localStorage.setItem(MODEL_CHOICE_KEY, String(sol.id))
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: MODEL_CHOICE_KEY }))
    })
    await ask('again')

    expect(named()).toEqual([terra.id, terra.id])
    await picker('Terra')
  })

  it('offers no last pick to follow in a chat already started', async () => {
    localStorage.setItem(MODEL_CHOICE_KEY, String(terra.id))
    open()
    await picker('Terra')
    await userEvent.click(await picker('Terra'))
    const follow = /^Use OpenAlgo's model/
    expect(await screen.findByRole('menuitemradio', { name: follow })).toHaveTextContent('Terra')
    await userEvent.keyboard('{Escape}')
    await ask('hello')

    await userEvent.click(await picker('Terra'))
    expect(await screen.findByRole('menuitemradio', { name: follow })).not.toHaveTextContent(
      'Terra'
    )
  })
})

describe("where the chat's model menu is", () => {
  const wide = window.innerWidth
  afterEach(() => {
    window.innerWidth = wide
  })

  /** Every model menu on the page, by where it is. */
  async function places() {
    await picker('Luna')
    const header = screen.getByRole('banner')
    return screen
      .getAllByRole('button', { name: /^Model / })
      .map((menu) => (header.contains(menu) ? 'header' : 'message box'))
  }

  it('is in the header of a wide page', async () => {
    window.innerWidth = 768
    open()
    expect(await places()).toEqual(['header'])
  })

  it('is in the message box of a narrow page, and not in the header too', async () => {
    window.innerWidth = 767
    open()
    expect(await places()).toEqual(['message box'])
  })

  it('moves with its model when the page is made narrow', async () => {
    const watched = vi.spyOn(window, 'matchMedia')
    open()
    await pick('Luna', /^Sol/)
    const narrowed = watched.mock.results
      .filter((_, call) => watched.mock.calls[call][0] === '(max-width: 767px)')
      .flatMap(({ value }) => vi.mocked((value as MediaQueryList).addEventListener).mock.calls)
      .map(([, listener]) => listener as () => void)

    window.innerWidth = 375
    act(() => {
      for (const tell of narrowed) tell()
    })

    expect(screen.getByRole('banner')).not.toContainElement(await picker('Sol'))
  })
})
