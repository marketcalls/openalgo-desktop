/**
 * A model's reasoning is set from its own row, in the words every picker uses
 * (web #2684), and below 768 a row is a card whose lines carry the header's
 * words (web #2864).
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentModel } from '@/api/agent'
import { render, screen, waitFor } from '@/test/test-utils'
import { RegisteredModelsTable } from './RegisteredModelsTable'

const MODEL = {
  id: 7,
  provider_kind: 'openai',
  model_name: 'gpt-6.2-sol',
  display_name: 'Sol',
  base_url: null,
  enabled: true,
  is_default: true,
  supports_reasoning: true,
  default_reasoning_effort: 'off',
  supports_vision: false,
  tools_unreliable: false,
  last_tested_at: '2027-01-01T00:00:00+00:00',
  last_test_ok: true,
  last_test_error: null,
  has_api_key: true,
  api_key_fingerprint: '...4321 sha256:aaaaaaaaaaaa',
  api_key_source: 'provider:openai',
  created_at: '2027-01-01T00:00:00+00:00',
  updated_at: '2027-01-01T00:00:00+00:00',
} as AgentModel

const api = vi.hoisted(() => ({ listModels: vi.fn(), updateModel: vi.fn() }))
vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: api.listModels,
  updateModel: api.updateModel,
}))

function show(model: AgentModel) {
  api.listModels.mockResolvedValue([model])
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <RegisteredModelsTable />
    </QueryClientProvider>
  )
}

describe('RegisteredModelsTable', () => {
  beforeEach(() => vi.clearAllMocks())

  it('sets the reasoning from the row, off shown as Auto', async () => {
    api.updateModel.mockResolvedValue({ ...MODEL, default_reasoning_effort: 'high' })
    show(MODEL)

    const picker = await screen.findByRole('combobox', { name: 'Reasoning for Sol' })
    expect(picker).toHaveTextContent('Auto')
    await userEvent.click(picker)
    await userEvent.click(await screen.findByRole('option', { name: 'High' }))
    await waitFor(() =>
      expect(api.updateModel).toHaveBeenCalledWith(7, { default_reasoning_effort: 'high' })
    )
  })

  it('offers no reasoning for a model that cannot reason', async () => {
    show({ ...MODEL, supports_reasoning: false })
    expect(await screen.findByText('Sol')).toBeInTheDocument()
    expect(screen.queryByRole('combobox')).not.toBeInTheDocument()
  })

  it('labels each line of a row with its column, for the card a phone shows', async () => {
    show(MODEL)
    const row = (await screen.findByText('Sol')).closest('tr')
    const labels = [...(row?.querySelectorAll('td[data-label]') ?? [])].map((cell) =>
      cell.getAttribute('data-label')
    )
    expect(labels).toEqual(['Provider', 'Key', 'Capabilities', 'Last test', 'Enabled', 'Default'])
    expect(row?.className).toContain('max-md:grid')
  })
})
