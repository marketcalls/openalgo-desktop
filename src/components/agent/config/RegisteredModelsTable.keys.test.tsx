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
import { AddModelDialog } from './AddModelDialog'
import {
  KEY_STAYS,
  movedModelKeyProblem,
  sharedKeyAnswers,
  sharedKeyElsewhere,
} from './modelKeyServer'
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

const api = vi.hoisted(() => ({
  listModels: vi.fn(),
  updateModel: vi.fn(),
  createModel: vi.fn(),
}))
vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: api.listModels,
  updateModel: api.updateModel,
  createModel: api.createModel,
}))

const SHARED = { ...MODEL, api_key_source: 'provider:openai_compatible' } as AgentModel
const SECOND = {
  ...MODEL,
  id: 8,
  display_name: 'Second',
  base_url: 'https://two.example/v1',
  has_api_key: false,
  api_key_fingerprint: null,
  api_key_source: null,
} as AgentModel

async function edit(model: AgentModel, baseUrl: string, others: AgentModel[] = []) {
  api.listModels.mockResolvedValue([model, ...others])
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <RegisteredModelsTable />
    </QueryClientProvider>
  )
  await userEvent.click(await screen.findByRole('button', { name: `Edit ${model.display_name}` }))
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

describe('a key shared by every model of a kind', () => {
  beforeEach(() => vi.clearAllMocks())

  it("is one server's: a second server's key is saved for its model only", async () => {
    api.updateModel.mockResolvedValue(SECOND)
    await edit(SECOND, 'https://two.example/v1', [SHARED])
    await userEvent.type(screen.getByLabelText('API key'), 'sk-second-server-2')
    expect(screen.getByLabelText('Store this key for')).toBeDisabled()
    expect(
      screen.getByText(/Qwen uses the shared key at https:\/\/one\.example/)
    ).toBeInTheDocument()
    await save()
    await waitFor(() =>
      expect(api.updateModel).toHaveBeenCalledWith(8, {
        api_key: 'sk-second-server-2',
        api_key_scope: 'model',
      })
    )
  })

  it('stays behind when its model moves, and the dialog says so', async () => {
    await edit(SHARED, 'https://two.example/v1')
    expect(
      screen.getByText(/belongs to the old address and is not sent to the new one/)
    ).toBeInTheDocument()
  })

  it('is asked for again in the words of the server', async () => {
    const request = 'Second needs its API key again. Enter the key for https://two.example.'
    await edit({ ...SECOND, api_key_request: request }, 'https://two.example/v1')
    expect(screen.getByText(request)).toBeInTheDocument()
    expect(screen.getByText('Edit the model to enter its key again')).toBeInTheDocument()
  })

  it('is not offered to a new model at another server', async () => {
    api.listModels.mockResolvedValue([SHARED])
    api.createModel.mockResolvedValue(SECOND)
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={client}>
        <AddModelDialog
          open
          onOpenChange={vi.fn()}
          providerKind="openai_compatible"
          modelName="second"
        />
      </QueryClientProvider>
    )
    const address = await screen.findByLabelText('Base URL')
    await userEvent.type(address, 'https://one.example/v2')
    expect(await screen.findByText(/Leave this blank to reuse it/)).toBeInTheDocument()
    await userEvent.clear(address)
    await userEvent.type(address, 'https://two.example/v1')
    expect(
      screen.getByText(/The saved key belongs to https:\/\/one\.example and is not sent/)
    ).toBeInTheDocument()
    await userEvent.type(screen.getByLabelText('API key'), 'sk-second-server-2')
    await userEvent.click(screen.getByRole('button', { name: 'Add model' }))
    await waitFor(() =>
      expect(api.createModel).toHaveBeenCalledWith(
        expect.objectContaining({ api_key: 'sk-second-server-2', api_key_scope: 'model' })
      )
    )
  })

  it('answers at its own server only', () => {
    const kind = 'openai_compatible'
    const at = (url: string) => [
      sharedKeyAnswers([SHARED, SECOND], kind, url),
      sharedKeyElsewhere([SHARED, SECOND], kind, url)?.server ?? null,
    ]
    expect(at('https://one.example/v9')).toEqual([true, null])
    expect(at('https://two.example/v1')).toEqual([false, 'https://one.example'])
    expect(at('https://')).toEqual([false, null])
    expect(sharedKeyElsewhere([SHARED], kind, 'https://two.example', SHARED.id)).toBeNull()
    expect(sharedKeyElsewhere([MODEL], kind, 'https://two.example')).toBeNull()
  })
})
