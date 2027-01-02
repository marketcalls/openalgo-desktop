import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactElement } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AgentSettings } from '@/api/agent'
import { InstructionsRow, ReasoningRow, SYSTEM_PROMPT_TOO_LONG } from './AgentBehaviourRows'

const api = vi.hoisted(() => ({ getSettings: vi.fn(), updateSettings: vi.fn() }))
vi.mock('@/api/agent', async (original) => ({
  ...(await original<typeof import('@/api/agent')>()),
  getSettings: api.getSettings,
  updateSettings: api.updateSettings,
}))

const settings = { system_prompt: null, default_reasoning_effort: 'off' } as AgentSettings

function mount(row: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}>{row}</QueryClientProvider>)
}

beforeEach(() => {
  vi.clearAllMocks()
  api.getSettings.mockResolvedValue({ data: settings, defaults: settings })
  api.updateSettings.mockImplementation(async (changes) => ({ ...settings, ...changes }))
})

describe('InstructionsRow', () => {
  it('writes the instructions, and sends nothing else', async () => {
    mount(<InstructionsRow />)
    expect(await screen.findByText('Built-in instructions')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Write' }))
    fireEvent.change(await screen.findByLabelText('Instructions'), {
      target: { value: 'Answer in Hindi.' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(api.updateSettings).toHaveBeenCalledWith({ system_prompt: 'Answer in Hindi.' })
    )
  })

  it('refuses text the server would refuse, before sending it', async () => {
    mount(<InstructionsRow />)
    fireEvent.click(await screen.findByRole('button', { name: 'Write' }))
    fireEvent.change(await screen.findByLabelText('Instructions'), {
      target: { value: 'a'.repeat(20_001) },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(SYSTEM_PROMPT_TOO_LONG)
    expect(api.updateSettings).not.toHaveBeenCalled()
  })
})

describe('ReasoningRow', () => {
  it('offers the plain words and saves the choice', async () => {
    mount(<ReasoningRow />)
    expect(await screen.findByText("The model's own setting")).toBeInTheDocument()
    await userEvent.click(screen.getByRole('combobox', { name: 'Reasoning' }))
    expect((await screen.findAllByRole('option')).map((option) => option.textContent)).toEqual([
      'Auto',
      'Low',
      'Medium',
      'High',
    ])
    await userEvent.click(screen.getByRole('option', { name: 'High' }))
    await waitFor(() =>
      expect(api.updateSettings).toHaveBeenCalledWith({ default_reasoning_effort: 'high' })
    )
  })
})
