/**
 * Agent settings as a list of sections beside the open one: each section has
 * its own address, the list says which is open, and an address that names no
 * section opens the first.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import { CONFIG_SECTIONS } from '@/components/agent/config/sections'
import AgentConfig from './AgentConfig'

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listModels: async () => [],
  getChatGptStatus: async () => {
    throw new Error('Not Found')
  },
  getVoiceConfig: async () => ({ data: {} }),
  getWebSearchConfig: async () => ({ data: {} }),
}))

vi.mock('@/components/layout/Navbar', () => ({ Navbar: () => null }))

function stub(text: string) {
  return () => <p>{text}</p>
}

vi.mock('@/components/agent/config/RegisteredModelsTable', () => ({
  RegisteredModelsTable: stub('models table'),
}))
vi.mock('@/components/agent/config/ProviderCatalogPanel', () => ({
  ProviderCatalogPanel: stub('provider catalogue'),
}))
vi.mock('@/components/agent/config/ChatAppsGroup', () => ({ ChatAppsGroup: stub('chat apps') }))
vi.mock('@/components/agent/config/ChatGptSubscriptionPanel', () => ({
  ChatGptSubscriptionPanel: stub('chatgpt panel'),
}))
vi.mock('@/components/agent/config/AgentBehaviourRows', () => ({
  InstructionsRow: stub('instructions row'),
  ReasoningRow: stub('reasoning row'),
}))
vi.mock('@/components/agent/config/ColorUserBubblesRow', () => ({
  ColorUserBubblesRow: stub('message colour row'),
}))
vi.mock('@/components/agent/config/FollowUpDefaultRow', () => ({
  FollowUpDefaultRow: stub('follow-up default row'),
}))
vi.mock('@/components/agent/config/MemoryNoticeRow', () => ({
  MemoryNoticeRow: stub('memory row'),
}))
vi.mock('@/components/agent/config/QuickModelRow', () => ({ QuickModelRow: stub('quick row') }))
vi.mock('@/components/agent/config/ShowUsageRow', () => ({
  ShowUsageRow: stub('show usage row'),
}))
vi.mock('@/components/agent/config/ShowToolCallsRow', () => ({
  ShowToolCallsRow: stub('show tool calls row'),
}))
vi.mock('@/components/agent/config/SpendLimitRow', () => ({
  SpendLimitRow: stub('spend limit row'),
}))
vi.mock('@/components/agent/config/UsagePanel', () => ({ UsagePanel: stub('usage panel') }))
vi.mock('@/components/agent/config/McpPanel', () => ({ McpPanel: stub('connectors panel') }))
vi.mock('@/components/agent/config/McpConnectorPage', () => ({
  McpConnectorPage: ({ kind, name }: { kind: string; name: string }) => (
    <p>{`the page of ${kind} ${name}`}</p>
  ),
}))
vi.mock('@/components/agent/config/TradingRow', () => ({ TradingRow: stub('trading row') }))
vi.mock('@/components/agent/config/TradingSafetyRows', () => ({
  KillSwitchRow: stub('kill switch row'),
  OrderLimitsRow: stub('limits row'),
}))

function Address() {
  return <output aria-label="address">{useLocation().pathname}</output>
}

function open(path: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/agent/config/:section?" element={<AgentConfig />} />
          <Route path="/agent/config/connectors/:kind/:name" element={<AgentConfig />} />
        </Routes>
        <Address />
      </MemoryRouter>
    </QueryClientProvider>
  )
}

function sectionList() {
  return screen.getByRole('navigation', { name: 'Settings sections' })
}

describe('AgentConfig', () => {
  it('lists every section and opens Models first, its table shown without a click', async () => {
    open('/agent/config')

    const links = within(sectionList()).getAllByRole('link')
    expect(links.map((link) => link.getAttribute('href'))).toEqual(
      CONFIG_SECTIONS.map((section) => `/agent/config/${section.slug}`)
    )
    expect(within(sectionList()).getByRole('link', { current: 'page' })).toHaveTextContent(
      /^Models/
    )
    expect(await screen.findByRole('heading', { name: 'Your models' })).toBeInTheDocument()
    expect(screen.getByText('models table')).toBeInTheDocument()
    expect(screen.getByText('provider catalogue')).toBeInTheDocument()
  })

  it('lists only sections that hold something, in the web order', () => {
    open('/agent/config')

    const names = within(sectionList())
      .getAllByRole('link')
      .map((link) => link.getAttribute('href')?.split('/').pop())
    expect(names).toEqual([
      'models',
      'behaviour',
      'usage',
      'trading',
      'chat-apps',
      'connectors',
      'web-search',
      'voice',
      'move',
    ])
  })

  it('opens a section from the list at its own address', async () => {
    open('/agent/config')

    await userEvent.click(within(sectionList()).getByRole('link', { name: /^Trading/ }))

    expect(screen.getByLabelText('address')).toHaveTextContent('/agent/config/trading')
    expect(within(sectionList()).getByRole('link', { current: 'page' })).toHaveTextContent(
      /^Trading/
    )
    expect(screen.getByText('trading row')).toBeInTheDocument()
    expect(screen.queryByText('models table')).not.toBeInTheDocument()
  })

  it('keeps the kill switch and the order limits beside the trading switch', () => {
    open('/agent/config/trading')

    expect(screen.getByText('kill switch row')).toBeInTheDocument()
    expect(screen.getByText('limits row')).toBeInTheDocument()
  })

  it('opens a section straight from a link to it', () => {
    open('/agent/config/behaviour')

    expect(screen.getByText('instructions row')).toBeInTheDocument()
    expect(screen.getByText('reasoning row')).toBeInTheDocument()
    expect(screen.getByText('memory row')).toBeInTheDocument()
    expect(screen.getByText('quick row')).toBeInTheDocument()
    expect(screen.getByText('show usage row')).toBeInTheDocument()
    expect(screen.getByText('message colour row')).toBeInTheDocument()
    expect(screen.getByText('spend limit row')).toBeInTheDocument()
    expect(within(sectionList()).getByRole('link', { current: 'page' })).toHaveTextContent(
      /^Behaviour and limits/
    )
  })

  it('keeps the usage by week in a section of its own', () => {
    open('/agent/config/usage')

    expect(screen.getByText('usage panel')).toBeInTheDocument()
    expect(screen.queryByText('show usage row')).not.toBeInTheDocument()
  })

  it("opens a connector's own page inside the Connectors section", async () => {
    open('/agent/config/connectors/custom/acme')

    expect(screen.getByText('the page of custom acme')).toBeInTheDocument()
    const current = within(sectionList()).getByRole('link', { current: 'page' })
    expect(current).toHaveTextContent(/^Connectors/)
    await userEvent.click(current)
    expect(screen.getByText('connectors panel')).toBeInTheDocument()
  })

  it('opens the ChatGPT plan in place, one row at a time', async () => {
    open('/agent/config/models')

    expect(screen.queryByText('chatgpt panel')).not.toBeInTheDocument()
    await userEvent.click(await screen.findByRole('button', { name: 'Set up' }))
    expect(screen.getByText('chatgpt panel')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Close' }))
    expect(screen.queryByText('chatgpt panel')).not.toBeInTheDocument()
  })

  it('opens Models for an address that names no section', async () => {
    open('/agent/config/nothing')

    expect(await screen.findByLabelText('address')).toHaveTextContent(/^\/agent\/config$/)
    expect(screen.getByText('models table')).toBeInTheDocument()
  })
})
