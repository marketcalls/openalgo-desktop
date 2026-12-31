/**
 * Desktop: a saved key stays with the server it was given for. The edit
 * dialog says so before anything is sent; the server refuses the same edit
 * (`src-tauri/src/agent/models/tests.rs`).
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentModel } from '@/api/agent'
import { render, screen, waitFor } from '@/test/test-utils'
import { KEY_STAYS, movedModelKeyProblem } from './modelKeyServer'
import { RegisteredModelsTable } from './RegisteredModelsTable'

const MODEL = {
  id: 7,
  provider_kind: 'openai_compatible',
  model_name: 'qwen',
  display_name: 'Qwen',
  base_url: 'https://one.example/v1',
  enabled: true,
  is_default: true,
  supports_reasoning: false,
  default_reasoning_effort: 'off',
  supports_vision: false,
  tools_unreliable: false,
  last_tested_at: null,
  last_test_ok: null,
  last_test_error: null,
  has_api_key: true,
  api_key_fingerprint: '...4321 sha256:aaaaaaaaaaaa',
  api_key_source: 'model:7',
  created_at: '2027-01-01T00:00:00+00:00',
  updated_at: '2027-01-01T00:00:00+00:00',
} as AgentModel

const api = vi.hoisted(() => ({ listModels: vi.fn(), updateModel: vi.fn() }))
vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: api.listModels,
  updateModel: api.updateModel,
}))

async function edit(model: AgentModel, baseUrl: string) {
  api.listModels.mockResolvedValue([model])
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <RegisteredModelsTable />
    </QueryClientProvider>
  )
  await userEvent.click(await screen.findByRole('button', { name: /edit/i }))
  const field = await screen.findByLabelText('Base URL')
  await userEvent.clear(field)
  await userEvent.type(field, baseUrl)
}

const save = () => userEvent.click(screen.getByRole('button', { name: /^save/i }))

describe('a model key and its server', () => {
  beforeEach(() => vi.clearAllMocks())

  it('asks for the key again when the address moves to another server', async () => {
    api.updateModel.mockResolvedValue(MODEL)
    await edit(MODEL, 'https://two.example/v1')
    await save()
    expect(await screen.findByText(KEY_STAYS)).toBeInTheDocument()
    expect(api.updateModel).not.toHaveBeenCalled()

    await userEvent.type(screen.getByLabelText('API key'), 'sk-second-server-2')
    await save()
    await waitFor(() =>
      expect(api.updateModel).toHaveBeenCalledWith(7, {
        base_url: 'https://two.example/v1',
        api_key: 'sk-second-server-2',
        api_key_scope: 'model',
      })
    )
  })

  it('keeps the key for another path of the same server', async () => {
    api.updateModel.mockResolvedValue(MODEL)
    await edit(MODEL, 'https://one.example/v2')
    await save()
    await waitFor(() =>
      expect(api.updateModel).toHaveBeenCalledWith(7, { base_url: 'https://one.example/v2' })
    )
  })

  it('refuses a move that brings only a key for every model', () => {
    const moved = (source: string | null, key: string, scope: 'model' | 'provider') =>
      movedModelKeyProblem(
        { ...MODEL, api_key_source: source },
        'http://one.example/v1',
        key,
        scope
      )
    expect(moved('model:7', 'sk-shared-key-1234', 'provider')).toBe(KEY_STAYS)
    expect(moved('model:7', 'sk-own-key-123456', 'model')).toBeNull()
    expect(moved(null, '', 'provider')).toBeNull()
  })
})
