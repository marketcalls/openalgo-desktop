import { onlineManager, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import { MEMORY_NOTICE_TITLE, MemoryNoticeRow } from './MemoryNoticeRow'

const settingsApi = vi.hoisted(() => ({
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  ...settingsApi,
}))

function renderRow() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryNoticeRow />
    </QueryClientProvider>
  )
}

describe('the noticing switch', () => {
  afterEach(() => onlineManager.setOnline(true))

  beforeEach(() => {
    settingsApi.getSettings.mockReset()
    settingsApi.updateSettings.mockReset()
  })

  it('reads off on a fresh install, says it is billed, and switches on', async () => {
    const stored = { memory_notice: false }
    settingsApi.getSettings.mockImplementation(async () => ({
      status: 'success',
      data: { ...stored },
    }))
    settingsApi.updateSettings.mockImplementation(async (values: { memory_notice: boolean }) => {
      stored.memory_notice = values.memory_notice
      return { ...stored }
    })
    const user = userEvent.setup()
    renderRow()

    const control = await screen.findByRole('switch', { name: MEMORY_NOTICE_TITLE })
    await waitFor(() => expect(control).toBeEnabled())
    expect(control).not.toBeChecked()
    expect(screen.getByText(/billed like an answer/)).toBeInTheDocument()
    expect(screen.getByText(/nor while the bot uses a skill you uploaded/)).toBeInTheDocument()
    await user.click(control)

    expect(settingsApi.updateSettings).toHaveBeenCalledWith({ memory_notice: true })
    await waitFor(() => expect(control).toBeChecked())
  })

  it('names the noticing setting when it cannot be changed', async () => {
    settingsApi.getSettings.mockResolvedValue({ status: 'success', data: { memory_notice: false } })
    settingsApi.updateSettings.mockRejectedValue(new Error('Network down'))
    const user = userEvent.setup()
    renderRow()

    const control = await screen.findByRole('switch', { name: MEMORY_NOTICE_TITLE })
    await waitFor(() => expect(control).toBeEnabled())
    await user.click(control)

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not change the noticing setting'
    )
  })

  it('switches off at once though the browser is offline', async () => {
    settingsApi.getSettings.mockResolvedValue({ status: 'success', data: { memory_notice: true } })
    settingsApi.updateSettings.mockResolvedValue({ memory_notice: false })
    const user = userEvent.setup()
    renderRow()
    const control = await screen.findByRole('switch', { name: MEMORY_NOTICE_TITLE })
    await waitFor(() => expect(control).toBeChecked())
    onlineManager.setOnline(false)

    await user.click(control)

    await waitFor(() =>
      expect(settingsApi.updateSettings).toHaveBeenCalledWith({ memory_notice: false })
    )
  })
})
