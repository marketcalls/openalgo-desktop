import { screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Routine, RoutineRun } from '@/api/agentRoutines'
import { routine, routineRun } from '@/test/automationFixtures'
import { renderWithQuery } from '@/test/queryRender'
import { AutomationPanel } from './AutomationPanel'

const server = vi.hoisted(() => ({
  runs: [] as RoutineRun[],
  titles: {} as Record<number, string | null>,
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  getConversation: async (id: number) => {
    if (!(id in server.titles)) throw new Error('Conversation not found')
    return { conversation: { id, title: server.titles[id] }, messages: [], openRequests: [] }
  },
}))

vi.mock('@/api/agentRoutines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentRoutines')>()),
  listRoutineRuns: async () => server.runs,
}))

function renderPanel(shown: Routine, address: string | null = null) {
  const noop = () => {}
  const onApproveCode = vi.fn()
  renderWithQuery(
    <AutomationPanel
      routine={shown}
      address={address}
      onAddressDone={noop}
      on={shown.enabled}
      switching={false}
      starting={false}
      undoing={false}
      replacing={false}
      refusal={null}
      onRun={noop}
      onToggle={noop}
      onApproveCode={onApproveCode}
      onEdit={noop}
      onUndo={noop}
      onDelete={noop}
      onReplaceAddress={noop}
      onOpenChat={noop}
    />
  )
  return { onApproveCode }
}

beforeEach(() => {
  server.runs = []
  server.titles = {}
})

describe('AutomationPanel', () => {
  it('shows the page a check watches, and that only woken runs count', () => {
    renderPanel(
      routine(3, {
        kind: 'check',
        runs_per_day: 375,
        check: { type: 'url', url: 'https://example.com/notices' },
        task: 'Tell me if it matters',
        last_run: routineRun({ status: 'ran', ai: false, outcome: 'The page has not changed.' }),
      })
    )

    expect(screen.getByText('Check then AI')).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'Its check' })).toHaveTextContent(
      'Watches https://example.com/notices'
    )
    expect(screen.getByText(/Only runs where its check wakes the bot count/)).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'Instructions' })).toHaveTextContent(
      'Tell me if it matters'
    )
  })

  it('shows what an AI routine is asked and how many runs it made', () => {
    renderPanel(routine(1))

    expect(screen.getByText('AI')).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'AI runs' })).toBeInTheDocument()
    expect(screen.getByText('Each run is asked')).toBeInTheDocument()
    expect(screen.queryByText(/Waiting for a free slot/)).toBeNull()
  })

  it('shows a new address once, and says when nothing outside can reach it', () => {
    const called = routine(1, { trigger: 'webhook', has_address: true })
    renderPanel(called, 'http://127.0.0.1:5000/agent/webhook/oaar_x')

    expect(screen.getByLabelText('Webhook address', { selector: 'input' })).toHaveValue(
      'http://127.0.0.1:5000/agent/webhook/oaar_x'
    )
    expect(screen.getByRole('alert')).toHaveTextContent('built-in ngrok tunnel')
  })

  it('says of an address it no longer has what a call to it does now', () => {
    renderPanel(routine(1, { trigger: 'webhook', has_address: true }))

    const section = screen.getByRole('region', { name: 'Webhook address' })
    expect(section).toHaveTextContent('The address was shown once')
    expect(section).toHaveTextContent('While it is paused, or you are signed out')
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('says how many runs wait ahead while its run waits behind others for a free slot', () => {
    renderPanel(routine(1, { queued: { ahead: 2, line: 'Waiting for a free slot (2 ahead)' } }))

    expect(screen.getByText('Waiting for a free slot (2 ahead)')).toBeInTheDocument()
  })

  it('says its run waits for your approval while its turn waits on you, with no place in line', () => {
    renderPanel(
      routine(1, { queued: { ahead: null, line: 'Waiting for your approval in the Inbox' } })
    )

    expect(screen.getByText('Waiting for your approval in the Inbox')).toBeInTheDocument()
    expect(screen.queryByText(/Waiting for a free slot/)).toBeNull()
  })

  it('names each run its See run button opens', async () => {
    server.runs = [
      routineRun({ id: 1, conversation_id: 40 }),
      routineRun({ id: 2, conversation_id: 41, scheduled_for: '2026-12-08T03:50:00+00:00' }),
    ]
    renderPanel(routine(1))

    expect(
      await screen.findByRole('button', { name: 'See run of Open check, Mon 07 Dec 2026, 09:20' })
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'See run of Open check, Tue 08 Dec 2026, 09:20' })
    ).toBeInTheDocument()
  })

  it('names the chat a routine reports into by its title', async () => {
    server.titles = { 12: 'Morning plan' }
    renderPanel(
      routine(1, { options: { web_search: true, trading_enabled: false, report_to: 12 } })
    )

    expect(await screen.findByText('Reports to the chat "Morning plan"')).toBeInTheDocument()
  })

  it('names a chat it cannot read by its number', async () => {
    renderPanel(
      routine(1, { options: { web_search: true, trading_enabled: false, report_to: 13 } })
    )

    expect(await screen.findByText('Reports to Chat #13')).toBeInTheDocument()
  })
})
