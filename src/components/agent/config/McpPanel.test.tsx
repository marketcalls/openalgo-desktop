import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useEffect, useState } from 'react'
import { MemoryRouter, Route, Routes, useLocation, useParams } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { McpConnector } from '@/api/agentMcp'
import { subscribeComposerPrefill } from '@/lib/agent/composer'
import { FakeMcpServer, wireMcpApi } from '@/test/mcpFakeServer'
import {
  builtinConnector,
  customConnector,
  NSE_DISCLAIMER,
  nseCashMarket,
  tool,
} from '@/test/mcpFixtures'
import { McpConnectorPage } from './McpConnectorPage'
import { McpPanel } from './McpPanel'
import { NOT_AVAILABLE_SENTENCE, STRICTER_SENTENCE } from './McpPermissions'

const api = vi.hoisted(() => ({
  getMcpConnectors: vi.fn(),
  probeMcpServer: vi.fn(),
  addMcpConnector: vi.fn(),
  changeMcpSignIn: vi.fn(),
  updateMcpConnector: vi.fn(),
  patchMcpConnector: vi.fn(),
  deleteMcpConnector: vi.fn(),
  testMcpConnector: vi.fn(),
}))

const settingsApi = vi.hoisted(() => ({
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
}))

vi.mock('@/api/agentMcp', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentMcp')>()),
  ...api,
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  ...settingsApi,
}))

let server: FakeMcpServer

function serve(rows: McpConnector[] = [builtinConnector(), nseCashMarket()]) {
  server = new FakeMcpServer(rows)
  wireMcpApi(api, server)
}

function PageAt() {
  const { kind = '', name = '' } = useParams()
  return <McpConnectorPage kind={kind} name={name} />
}

function Chat() {
  const [text, setText] = useState('')
  useEffect(() => subscribeComposerPrefill(setText), [])
  return <p>Chat with {text}</p>
}

function Where() {
  const location = useLocation()
  return <output aria-label="Address">{`${location.pathname}${location.search}`}</output>
}

function renderAt(path = '/agent/config/connectors') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/agent/config/connectors" element={<McpPanel />} />
          <Route path="/agent/config/connectors/:kind/:name" element={<PageAt />} />
          <Route path="/agent" element={<Chat />} />
        </Routes>
        <Where />
      </MemoryRouter>
    </QueryClientProvider>
  )
}

const page = (kind: 'module' | 'custom', name: string, tab?: string) =>
  `/agent/config/connectors/${kind}/${name}${tab ? `?tab=${tab}` : ''}`

function choice(group: string, name: string) {
  return within(screen.getByRole('group', { name: group })).getByRole('radio', { name })
}

async function heading(name: string) {
  return screen.findByRole('heading', { level: 2, name })
}

beforeEach(() => {
  serve()
  settingsApi.getSettings.mockReset()
  settingsApi.updateSettings.mockReset()
  settingsApi.getSettings.mockImplementation(async () => ({
    data: { mcp_enabled: server.mcpEnabled },
    defaults: {},
  }))
  settingsApi.updateSettings.mockImplementation(async (values: { mcp_enabled: boolean }) => {
    server.mcpEnabled = values.mcp_enabled
    return { mcp_enabled: values.mcp_enabled }
  })
})

describe('the connectors page', () => {
  it('shows NSE and the ones the trader added under Added', async () => {
    serve([builtinConnector(), nseCashMarket(), customConnector()])
    renderAt()

    const added = await screen.findByRole('region', { name: 'Added' })
    const nse = within(added).getByRole('link', { name: /NSE India/ })
    expect(nse).toHaveAttribute('href', '/agent/config/connectors/module/nse')
    expect(nse).toHaveTextContent('By National Stock Exchange of India Limited')
    expect(nse).toHaveTextContent('Added')
    const acme = within(added).getByRole('link', { name: /Acme research/ })
    expect(acme).toHaveAttribute('href', '/agent/config/connectors/custom/acme')
    expect(acme).toHaveTextContent('Custom connector · mcp.acme.example')
    expect(acme).toHaveTextContent('Off')
    expect(screen.queryByRole('region', { name: 'Available' })).toBeNull()
  })

  it('searches by name, vendor and host', async () => {
    const user = userEvent.setup()
    serve([builtinConnector(), customConnector()])
    renderAt()

    const search = await screen.findByRole('searchbox', { name: 'Search connectors' })
    await user.type(search, 'acme.example')
    expect(screen.getAllByRole('link').map((link) => link.textContent)).toEqual([
      expect.stringContaining('Acme research'),
    ])
    await user.clear(search)
    await user.type(search, 'National Stock')
    expect(screen.getByRole('link', { name: /NSE India/ })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: /Acme research/ })).toBeNull()
    await user.clear(search)
    await user.type(search, 'nothing like it')
    expect(screen.getByText('No connector matches "nothing like it".')).toBeInTheDocument()
  })

  it('says so when the list cannot be read, and reads it again when asked', async () => {
    const user = userEvent.setup()
    api.getMcpConnectors.mockRejectedValueOnce(new Error('Request failed with status code 500'))
    renderAt()

    expect(await screen.findByText('OpenAlgo could not list the connectors.')).toBeInTheDocument()
    expect(screen.queryByText('No connectors added yet.')).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Try again' }))
    expect(await screen.findByRole('link', { name: /NSE India/ })).toBeInTheDocument()
  })

  it('tells a connector that is paused from one whose last test failed', async () => {
    serve([
      customConnector({ enabled: true, status: 'unavailable', test_current: true }),
      customConnector({ key: 'other', title: 'Other', enabled: true, last_test_ok: false }),
    ])
    renderAt()

    expect(await screen.findByRole('link', { name: /Acme research/ })).toHaveTextContent('Paused')
    expect(screen.getByRole('link', { name: /Other/ })).toHaveTextContent('Failing')
  })

  it("switches the agent's connectors off", async () => {
    const user = userEvent.setup()
    renderAt()

    const toggle = await screen.findByRole('switch', { name: 'Let the agent use connectors' })
    await waitFor(() => expect(toggle).toBeChecked())
    await user.click(toggle)
    expect(settingsApi.updateSettings).toHaveBeenCalledWith({ mcp_enabled: false })
  })

  it('offers NSE again once it is switched off, and adds both its servers', async () => {
    const user = userEvent.setup()
    serve([builtinConnector({ enabled: false }), nseCashMarket({ enabled: false })])
    renderAt()

    expect(await screen.findByText('No connectors added yet.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Add connector' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Browse built-in connectors' }))
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Available' })).toHaveFocus())
    await user.click(screen.getByRole('link', { name: /NSE India/ }))
    await user.click(await screen.findByRole('button', { name: 'Add' }))
    await waitFor(() =>
      expect(api.patchMcpConnector).toHaveBeenCalledWith('nse_bhavcopy', { enabled: true })
    )
    expect(api.patchMcpConnector).toHaveBeenCalledWith('nse_cm_market', { enabled: true })
    expect(await screen.findByText('Added')).toBeInTheDocument()
  })

  it('adds a custom connector and opens its Permissions tab', async () => {
    const user = userEvent.setup()
    renderAt()

    await user.click(await screen.findByRole('button', { name: 'Add connector' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Add custom connector' }))
    const dialog = await screen.findByRole('dialog')
    await user.type(within(dialog).getByLabelText('Server URL'), 'https://mcp.acme.example/mcp')
    await user.click(within(dialog).getByRole('button', { name: 'Continue' }))
    await user.click(await within(dialog).findByRole('button', { name: 'Test and add' }))

    expect(await heading('Acme MCP')).toBeInTheDocument()
    expect(screen.getByRole('status', { name: 'Address' })).toHaveTextContent(
      '/agent/config/connectors/custom/acme_mcp?tab=permissions'
    )
    expect(await screen.findByRole('region', { name: 'Read-only tools (1)' })).toBeInTheDocument()
  })

  it('offers no custom connector once the limit is reached', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    api.getMcpConnectors.mockImplementation(async () => ({ ...server.listing(), max_custom: 1 }))
    renderAt()

    expect(
      await screen.findByText(/You have 1 custom connectors, the most OpenAlgo keeps/)
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Add connector' }))
    expect(await screen.findByRole('menuitem', { name: 'Add custom connector' })).toHaveAttribute(
      'aria-disabled',
      'true'
    )
  })
})

describe("a connector's page", () => {
  it("lists NSE's built-in servers, each with its own switch, and the facts beside them", async () => {
    const user = userEvent.setup()
    renderAt(page('module', 'nse'))

    expect(await heading('NSE India')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Built-in servers' })).toBeInTheDocument()
    expect(screen.getByText('Prices of every session.')).toBeInTheDocument()
    expect(screen.getByText(NSE_DISCLAIMER)).toBeInTheDocument()
    expect(screen.getByText('No sign-in needed')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Terms of use' })).toHaveAttribute(
      'rel',
      'noopener noreferrer'
    )
    expect(document.querySelector('img')).toBeNull()
    expect(screen.getByRole('switch', { name: 'Use NSE cash market' })).toBeChecked()
    await user.click(screen.getByRole('switch', { name: 'Use NSE bhavcopy' }))
    expect(api.patchMcpConnector).toHaveBeenCalledWith('nse_bhavcopy', { enabled: false })

    await user.click(screen.getByRole('button', { name: 'More actions' }))
    expect(await screen.findByRole('menuitem', { name: 'Turn off' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Remove' })).toBeNull()
  })

  it('opens the chat with a sentence started, and sends nothing', async () => {
    const user = userEvent.setup()
    renderAt(page('module', 'nse'))

    await user.click(await screen.findByRole('button', { name: 'Try in chat' }))
    expect(await screen.findByText('Chat with What can you do with NSE India?')).toBeInTheDocument()
  })

  it.each([
    ['is off', {}, 'Switch it on first.'],
    [
      'is paused',
      { enabled: true, test_current: true, status: 'unavailable' as const },
      'It is paused after not answering. Try again in a minute.',
    ],
    [
      'failed its last test',
      { enabled: true, test_current: true, last_test_ok: false },
      'Its last test failed. Test it again first.',
    ],
  ])('offers no Try in chat while the connector %s', async (_name, state, why) => {
    serve([customConnector(state)])
    renderAt(page('custom', 'acme'))

    expect(await screen.findByRole('button', { name: 'Try in chat' })).toBeDisabled()
    expect(screen.getByText(why)).toBeVisible()
  })

  it('says when there is no connector at that address', async () => {
    renderAt(page('custom', 'nothere'))

    expect(await screen.findByText(/There is no connector here/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Connectors' })).toBeInTheDocument()
  })

  it('switches a custom connector on only once its test passed', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme'))

    const toggle = await screen.findByRole('switch', { name: 'Use Acme research' })
    expect(toggle).toBeDisabled()
    expect(screen.getByText('https://mcp.acme.example/mcp')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Test connection' }))
    expect(api.testMcpConnector).toHaveBeenCalledWith('acme')
    expect(
      await screen.findByText('Connected to Acme research. It offers 2 tools.')
    ).toBeInTheDocument()
    await waitFor(() => expect(toggle).toBeEnabled())
    await user.click(toggle)
    expect(
      await screen.findByText('On. The agent can use 2 tools, as the Permissions tab sets them.')
    ).toBeInTheDocument()
  })

  it('says why a test failed and keeps it off', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    server.testOk = false
    renderAt(page('custom', 'acme'))

    await user.click(await screen.findByRole('button', { name: 'Test connection' }))
    expect(
      await screen.findByText('Acme research did not answer. It stays off until a test passes.')
    ).toBeInTheDocument()
    expect(screen.getByRole('switch', { name: 'Use Acme research' })).toBeDisabled()
  })

  it('removes a custom connector once the trader confirms, then goes back to the list', async () => {
    const user = userEvent.setup()
    serve([builtinConnector(), customConnector()])
    renderAt(page('custom', 'acme'))

    await heading('Acme research')
    await user.click(screen.getByRole('button', { name: 'More actions' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Remove' }))
    const confirm = await screen.findByRole('dialog', { name: 'Remove Acme research?' })
    await user.click(within(confirm).getByRole('button', { name: 'Remove' }))

    await waitFor(() => expect(api.deleteMcpConnector).toHaveBeenCalledWith('acme'))
    const added = await screen.findByRole('region', { name: 'Added' })
    await waitFor(() =>
      expect(within(added).queryByRole('link', { name: /Acme research/ })).toBeNull()
    )
  })
})

describe('the Permissions tab', () => {
  const notes = (overrides: Partial<McpConnector> = {}) =>
    customConnector({
      enabled: true,
      test_current: true,
      last_tested_at: '2027-01-01T04:00:00+00:00',
      tools: [
        tool('search_notes', { group: 'read', permission: 'allow' }),
        tool('save_note', { permission: 'allow' }),
        tool('delete_note', { destructive_hint: true, permission: 'ask', own_permission: 'ask' }),
      ],
      ...overrides,
    })
  /** Every change says which list of tools it was chosen from. */
  const chosenFrom = { tested_at: '2027-01-01T04:00:00+00:00' }

  it('groups the tools by what they do, with a count, and marks one that deletes', async () => {
    serve([notes()])
    renderAt(page('custom', 'acme', 'permissions'))

    expect(await screen.findByRole('region', { name: 'Read-only tools (1)' })).toBeInTheDocument()
    const writes = screen.getByRole('region', { name: /^Write\/delete tools \(2\)/ })
    expect(writes).toHaveTextContent('Mixed')
    expect(within(writes).getByText('Deletes or overwrites')).toBeInTheDocument()
    expect(choice('Permission for save_note', 'Allow')).toBeChecked()
    expect(choice('Permission for delete_note', 'Ask first')).toBeChecked()
    expect(
      within(screen.getByRole('group', { name: 'Permission for every tool in Write/delete tools' }))
        .getAllByRole('radio')
        .filter((radio) => (radio as HTMLInputElement).checked)
    ).toEqual([])
  })

  it('sets one tool, and puts it back on the default', async () => {
    const user = userEvent.setup()
    serve([notes()])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: 'Read-only tools (1)' })
    await user.click(choice('Permission for search_notes', 'Blocked'))
    expect(api.patchMcpConnector).toHaveBeenCalledWith('acme', {
      permissions: { search_notes: 'block' },
      ...chosenFrom,
    })
    await waitFor(() => expect(choice('Permission for search_notes', 'Blocked')).toBeChecked())

    const reads = screen.getByRole('region', { name: 'Read-only tools (1)' })
    await user.click(within(reads).getByRole('button', { name: 'Use default' }))
    expect(api.patchMcpConnector).toHaveBeenLastCalledWith('acme', {
      permissions: { search_notes: null },
      ...chosenFrom,
    })
    await waitFor(() => expect(within(reads).getByText('Uses default')).toBeInTheDocument())
  })

  it('changes nothing when a tool on the default is set to what it already has', async () => {
    const user = userEvent.setup()
    serve([notes()])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: 'Read-only tools (1)' })
    await user.click(choice('Permission for save_note', 'Allow'))
    expect(api.patchMcpConnector).not.toHaveBeenCalled()
  })

  it('sets the default for every tool not set on its own', async () => {
    const user = userEvent.setup()
    serve([notes()])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: 'Read-only tools (1)' })
    expect(choice('Default permission for Acme research', 'Allow')).toBeChecked()
    await user.click(choice('Default permission for Acme research', 'Ask first'))
    expect(api.patchMcpConnector).toHaveBeenCalledWith('acme', {
      default_permission: 'ask',
      ...chosenFrom,
    })
    await waitFor(() => expect(choice('Permission for save_note', 'Ask first')).toBeChecked())
    expect(choice('Permission for delete_note', 'Ask first')).toBeChecked()
  })

  it('never offers Allow on a locked tool, and Allow on its group skips it', async () => {
    const user = userEvent.setup()
    const lock = 'Its service does not say that it only reads, so it always asks you first.'
    serve([
      notes({
        tools: [
          tool('save_note', { permission: 'ask' }),
          tool('transfer_notes', { permission: 'ask', locked: lock }),
        ],
      }),
    ])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: /^Write\/delete tools/ })
    expect(choice('Permission for transfer_notes', 'Allow')).toBeDisabled()
    expect(screen.getByText('Always asks first or stays blocked')).toBeInTheDocument()
    expect(screen.getByText('Allow skips the tools that always ask first.')).toBeInTheDocument()
    await user.click(choice('Permission for every tool in Write/delete tools', 'Allow'))
    expect(api.patchMcpConnector).toHaveBeenCalledWith('acme', {
      permissions: { save_note: 'allow' },
      ...chosenFrom,
    })
  })

  it('says which tools the connector keeps for its own page', async () => {
    const kept = /^Kept for this connector's own page in the chat/
    serve([notes({ tools: [tool('search_notes'), tool('save_board', { app_only: true })] })])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: /^Write\/delete tools/ })
    expect(screen.getAllByText(kept)).toHaveLength(1)
    expect(screen.getByText(kept).closest('li')).toHaveTextContent('save_board')
    expect(choice('Permission for save_board', 'Blocked')).toBeEnabled()
  })

  it('offers no Allow on a group in which every tool is locked', async () => {
    serve([notes({ tools: [tool('save_note', { locked: 'It always asks you first.' })] })])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: /^Write\/delete tools/ })
    expect(choice('Permission for every tool in Write/delete tools', 'Allow')).toBeDisabled()
  })

  it('says why a tool that was allowed asks first, until it is allowed again', async () => {
    const user = userEvent.setup()
    serve([
      notes({
        tools: [
          tool('search_notes', { group: 'read', own_permission: 'allow', review: 'changed' }),
          tool('read_later', { group: 'read', review: 'new' }),
        ],
      }),
    ])
    renderAt(page('custom', 'acme', 'permissions'))

    expect(await screen.findByText(/^Changed since you allowed it/)).toBeInTheDocument()
    expect(screen.getByText(/^You have not allowed this one yet/)).toBeInTheDocument()
    expect(choice('Permission for search_notes', 'Ask first')).toBeChecked()
    await user.click(choice('Permission for search_notes', 'Allow'))
    expect(api.patchMcpConnector).toHaveBeenCalledWith('acme', {
      permissions: { search_notes: 'allow' },
      ...chosenFrom,
    })
    await waitFor(() => expect(screen.queryByText(/^Changed since you allowed it/)).toBeNull())
  })

  it('has one section per server for a module with several', async () => {
    renderAt(page('module', 'nse', 'permissions'))

    expect(await screen.findByRole('region', { name: 'NSE bhavcopy' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'NSE cash market' })).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: /^Write\/delete tools/ })).toBeNull()
    expect(screen.queryByText(STRICTER_SENTENCE)).toBeNull()
  })

  it('names the tools that read as trading actions, with no control for them', async () => {
    serve([notes({ unavailable_tools: [{ name: 'place_order', title: 'Place order' }] })])
    renderAt(page('custom', 'acme', 'permissions'))

    expect(await screen.findByText('Not available (1)')).toBeInTheDocument()
    expect(screen.getByText(NOT_AVAILABLE_SENTENCE)).toBeInTheDocument()
    expect(screen.getByText('place_order')).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: /place_order|Place order/ })).toBeNull()
  })

  it('says why a change was refused', async () => {
    const user = userEvent.setup()
    serve([notes()])
    renderAt(page('custom', 'acme', 'permissions'))

    await screen.findByRole('region', { name: 'Read-only tools (1)' })
    const row = server.rows[0] as McpConnector
    row.last_tested_at = '2027-01-01T05:00:00+00:00'
    await user.click(choice('Permission for search_notes', 'Blocked'))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'This connector was changed meanwhile. Try again.'
    )
    expect(choice('Permission for search_notes', 'Allow')).toBeChecked()
  })
})

describe('the Configuration tab', () => {
  it('saves new details, which switch it off until a test passes', async () => {
    const user = userEvent.setup()
    serve([customConnector({ enabled: true, test_current: true, last_test_ok: true })])
    renderAt(page('custom', 'acme', 'configuration'))

    const name = await screen.findByLabelText('Name')
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    await user.clear(name)
    await user.type(name, 'Acme notes')
    await user.type(screen.getByLabelText('Describe when to use it'), 'Research notes.')
    expect(
      screen.getByText('Saving switches it off until a test passes with the new settings.')
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() =>
      expect(api.updateMcpConnector).toHaveBeenCalledWith('acme', {
        title: 'Acme notes',
        url: 'https://mcp.acme.example/mcp',
        description: 'Research notes.',
        use_for: 'Research notes.',
        headers: { 'X-Api-Key': true },
      })
    )
    expect(
      await screen.findByText('Saved. Test the connection on the Overview tab, then switch it on.')
    ).toBeInTheDocument()
  })

  it('asks for a saved key again before it saves an address on another server', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    const address = await screen.findByLabelText('Server address')
    expect(screen.getByLabelText('New value for X-Api-Key')).toHaveAttribute(
      'placeholder',
      'Leave blank to keep the saved value'
    )
    await user.clear(address)
    await user.type(address, 'https://mcp.other.example/mcp')
    const value = screen.getByLabelText('New value for X-Api-Key')
    expect(value).toHaveAttribute('placeholder', 'Enter it again for the new address')
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    expect(screen.getByRole('alert')).toHaveTextContent(
      'The new address is on a different server. Enter the value of X-Api-Key again'
    )
    expect(api.updateMcpConnector).not.toHaveBeenCalled()

    await user.type(value, 'key-for-the-other-one')
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() =>
      expect(api.updateMcpConnector).toHaveBeenCalledWith(
        'acme',
        expect.objectContaining({
          url: 'https://mcp.other.example/mcp',
          headers: { 'X-Api-Key': 'key-for-the-other-one' },
        })
      )
    )
    expect(document.body.innerHTML).not.toContain('key-for-the-other-one')
  })

  it('keeps a saved key for a new path on the same server', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    const address = await screen.findByLabelText('Server address')
    await user.clear(address)
    await user.type(address, 'https://mcp.acme.example/v2/mcp')
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() =>
      expect(api.updateMcpConnector).toHaveBeenCalledWith(
        'acme',
        expect.objectContaining({
          url: 'https://mcp.acme.example/v2/mcp',
          headers: { 'X-Api-Key': true },
        })
      )
    )
  })

  it('changes how it connects once the new way answers', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    expect(
      await screen.findByRole('heading', { name: 'How OpenAlgo connects to Acme research' })
    ).toBeInTheDocument()
    expect(screen.getByText('In use').closest('p')).toHaveTextContent('API key')
    const none = screen.getByText('No sign-in').closest('div.px-4') as HTMLElement
    await user.click(within(none).getByRole('button', { name: 'Use this' }))
    await user.click(within(none).getByRole('button', { name: 'Remove X-Api-Key' }))
    await user.click(within(none).getByRole('button', { name: 'Save' }))

    await waitFor(() =>
      expect(api.changeMcpSignIn).toHaveBeenCalledWith('acme', {
        auth_method: 'none',
        headers: {},
      })
    )
    await waitFor(() =>
      expect(screen.getByText('In use').closest('p')).toHaveTextContent('No sign-in')
    )
  })

  it('removes the API key once the trader confirms', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    await screen.findByRole('heading', { name: 'How OpenAlgo connects to Acme research' })
    await user.click(screen.getByRole('button', { name: 'Remove' }))
    const confirm = await screen.findByRole('dialog', { name: 'Remove the API key?' })
    await user.click(within(confirm).getByRole('button', { name: 'Remove' }))

    await waitFor(() =>
      expect(api.changeMcpSignIn).toHaveBeenCalledWith('acme', {
        auth_method: 'none',
        headers: {},
      })
    )
  })

  it('keeps the current way when the new one is refused, and says why', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    server.testOk = false
    renderAt(page('custom', 'acme', 'configuration'))

    await screen.findByRole('heading', { name: 'How OpenAlgo connects to Acme research' })
    const none = screen.getByText('No sign-in').closest('div.px-4') as HTMLElement
    await user.click(within(none).getByRole('button', { name: 'Use this' }))
    await user.click(within(none).getByRole('button', { name: 'Save' }))

    expect(await screen.findByText('Acme research refused the connection.')).toBeInTheDocument()
    expect(screen.getByText('In use').closest('p')).toHaveTextContent('API key')
  })

  it('keeps the details in step with a new way of connecting, and what the trader typed', async () => {
    const user = userEvent.setup()
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    const name = await screen.findByLabelText('Name')
    await user.clear(name)
    await user.type(name, 'Acme notes')
    const none = screen.getByText('No sign-in').closest('div.px-4') as HTMLElement
    await user.click(within(none).getByRole('button', { name: 'Use this' }))
    await user.click(within(none).getByRole('button', { name: 'Remove X-Api-Key' }))
    await user.click(within(none).getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(screen.getByText('In use').closest('p')).toHaveTextContent('No sign-in')
    )

    expect(screen.getByLabelText('Name')).toHaveValue('Acme notes')
    expect(screen.queryByRole('button', { name: 'Remove X-Api-Key' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() =>
      expect(api.updateMcpConnector).toHaveBeenCalledWith('acme', {
        title: 'Acme notes',
        url: 'https://mcp.acme.example/mcp',
        description: 'Research notes.',
        use_for: '',
        headers: {},
      })
    )
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it("switches a connector's own views off and on again", async () => {
    const user = userEvent.setup()
    serve([customConnector({ has_views: true })])
    renderAt(page('custom', 'acme', 'configuration'))

    const views = await screen.findByRole('switch', { name: /^Show views from .* in chat$/ })
    expect(views).toBeChecked()
    await user.click(views)
    expect(api.patchMcpConnector).toHaveBeenCalledWith('acme', { show_views: false })
    await waitFor(() => expect(views).not.toBeChecked())
    await user.click(views)
    await waitFor(() => expect(views).toBeChecked())
  })

  it('offers no such switch for a connector that has no view', async () => {
    serve([customConnector()])
    renderAt(page('custom', 'acme', 'configuration'))

    await screen.findByLabelText('Name')
    expect(screen.queryByText('Show its views in chat')).not.toBeInTheDocument()
  })

  it('has nothing to set up for a module that needs no key', async () => {
    renderAt(page('module', 'nse', 'configuration'))

    expect(await screen.findByText(/Nothing to set up/)).toBeInTheDocument()
  })
})

describe('what the connector code may touch', () => {
  it.each([
    'api/agentMcp.ts',
    'components/agent/config/McpPanel.tsx',
    'components/agent/config/McpConnectorCard.tsx',
    'components/agent/config/McpConnectorPage.tsx',
    'components/agent/config/McpConnectorDialog.tsx',
    'components/agent/config/McpConfiguration.tsx',
    'components/agent/config/McpOverview.tsx',
    'components/agent/config/McpPermissions.tsx',
    'components/agent/config/McpSignInMethod.tsx',
    'components/agent/config/mcpSignInDraft.ts',
    'components/agent/config/mcpServerMove.ts',
    'components/agent/config/mcpConnectors.ts',
    'components/agent/config/McpHeaderRows.tsx',
    'components/agent/config/mcpHeaders.ts',
    'components/agent/config/mcpPaste.ts',
    'components/agent/config/ConnectorLogo.tsx',
    'components/agent/config/McpViewsSwitch.tsx',
    'api/agentApps.ts',
    'components/agent/mcpApps/McpAppCard.tsx',
    'components/agent/mcpApps/McpAppDialogs.tsx',
    'components/agent/mcpApps/McpAppReport.tsx',
    'lib/agent/mcpApps/bridge.ts',
    'lib/agent/mcpApps/frameHost.ts',
  ])('%s never touches browser storage or the console', (file) => {
    const source = readFileSync(join(process.cwd(), 'src', file), 'utf8')
    expect(source).not.toMatch(/\b(?:localStorage|sessionStorage|indexedDB|document\.cookie)\b/)
    expect(source).not.toMatch(/\bconsole\./)
  })
})
