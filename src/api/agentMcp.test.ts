import { beforeEach, describe, expect, it, vi } from 'vitest'
import { builtinConnector, customConnector, tool } from '@/test/mcpFixtures'
import {
  addMcpConnector,
  changeMcpSignIn,
  connectorIconPath,
  connectorPagePath,
  deleteMcpConnector,
  getMcpConnectors,
  isConnectorPage,
  mcpErrorMessage,
  normalizeConnector,
  patchMcpConnector,
  probeMcpServer,
  signInPageLink,
  testMcpConnector,
  updateMcpConnector,
} from './agentMcp'

const client = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  put: vi.fn(),
  patch: vi.fn(),
  delete: vi.fn(),
}))

vi.mock('./client', () => ({ webClient: client }))

const ADDRESS = 'https://mcp.acme.example/mcp'

beforeEach(() => {
  for (const method of Object.values(client)) method.mockReset()
})

describe('connector routes', () => {
  it('lists builtin rows first, then custom rows', async () => {
    client.get.mockResolvedValue({
      data: {
        status: 'success',
        enabled: true,
        max_custom: 20,
        servers: [customConnector(), builtinConnector()],
      },
    })

    const listing = await getMcpConnectors()
    expect(client.get).toHaveBeenCalledWith('/agent/api/mcp')
    expect(listing.enabled).toBe(true)
    expect(listing.servers).toEqual([builtinConnector(), customConnector()])
  })

  it('reads a listing with missing fields as empty and off, with the default limit', async () => {
    client.get.mockResolvedValue({ data: { status: 'success' } })

    expect(await getMcpConnectors()).toEqual({
      enabled: false,
      servers: [],
      modules: [],
      max_custom: 20,
    })
  })

  it('reads the bundled modules, dropping a bad slug and any link that is not https', async () => {
    client.get.mockResolvedValue({
      data: {
        status: 'success',
        servers: [],
        modules: [
          {
            slug: 'nse',
            name: 'NSE India',
            vendor: 'NSE',
            homepage: 'http://www.nseindia.com/',
            terms_url: 'https://www.nseindia.com/terms',
            highlights: [{ title: 'Bhavcopy', text: 'Daily prices.' }, { text: 'no title' }],
            keys: ['nse_bhavcopy', 7],
          },
          { slug: '../etc', name: 'Bad' },
        ],
      },
    })

    const { modules } = await getMcpConnectors()
    expect(modules.map((module) => module.slug)).toEqual(['nse'])
    expect(modules[0]?.homepage).toBeNull()
    expect(modules[0]?.terms_url).toBe('https://www.nseindia.com/terms')
    expect(modules[0]?.highlights).toEqual([{ title: 'Bhavcopy', text: 'Daily prices.' }])
    expect(modules[0]?.keys).toEqual(['nse_bhavcopy'])
  })

  it('edits, switches, changes the sign-in and deletes by key', async () => {
    const saved = { data: { status: 'success', data: customConnector() } }
    client.put.mockResolvedValue(saved)
    client.patch.mockResolvedValue(saved)
    client.delete.mockResolvedValue({ data: { status: 'success' } })

    const edit = {
      title: 'Acme',
      url: 'https://mcp.acme.example/v2/mcp',
      description: '',
      use_for: '',
      headers: { 'X-Api-Key': true as const },
    }
    expect((await updateMcpConnector('acme', edit))?.key).toBe('acme')
    expect(client.put).toHaveBeenLastCalledWith('/agent/api/mcp/servers/acme', edit)
    await changeMcpSignIn('acme', { auth_method: 'none', headers: {} })
    expect(client.put).toHaveBeenLastCalledWith('/agent/api/mcp/servers/acme/auth', {
      auth_method: 'none',
      headers: {},
    })
    await patchMcpConnector('acme', { enabled: false })
    expect(client.patch).toHaveBeenCalledWith('/agent/api/mcp/servers/acme', { enabled: false })
    await deleteMcpConnector('acme')
    expect(client.delete).toHaveBeenCalledWith('/agent/api/mcp/servers/acme')
  })

  it('tests one connector', async () => {
    client.post.mockResolvedValue({
      data: {
        status: 'success',
        results: [{ key: 'acme', ok: true, latency_ms: 120, tool_count: 1, message: 'Connected.' }],
      },
    })

    expect(await testMcpConnector('acme')).toEqual([
      { key: 'acme', ok: true, message: 'Connected.' },
    ])
    expect(client.post).toHaveBeenCalledWith('/agent/api/mcp/test', { server: 'acme' })
  })

  it('probes an address and reads what it found', async () => {
    client.post.mockResolvedValueOnce({
      data: {
        status: 'success',
        data: {
          url: ADDRESS,
          host: 'mcp.acme.example',
          detected: 'oauth',
          registration: true,
          provider: 'accounts.acme.example',
          token_host: 'tokens.acme.example',
          callback: 'http://127.0.0.1:5000/agent/mcp/oauth/callback',
        },
      },
    })

    expect(await probeMcpServer(ADDRESS)).toEqual({
      url: ADDRESS,
      host: 'mcp.acme.example',
      detected: 'oauth',
      registration: true,
      client_credentials: false,
      provider: 'accounts.acme.example',
      token_host: 'tokens.acme.example',
      sign_in_refused: null,
      callback: 'http://127.0.0.1:5000/agent/mcp/oauth/callback',
      name: 'mcp.acme.example',
    })
    expect(client.post).toHaveBeenCalledWith('/agent/api/mcp/probe', { url: ADDRESS })

    client.post.mockResolvedValueOnce({ data: { status: 'success', data: { detected: 'magic' } } })
    expect((await probeMcpServer(ADDRESS)).detected).toBe('none')
  })

  it('adds a connector with its header values and nothing else', async () => {
    client.post.mockResolvedValue({ data: { status: 'success', data: customConnector() } })
    const body = {
      title: 'Acme research',
      url: ADDRESS,
      auth_method: 'header' as const,
      headers: { 'X-Api-Key': 'typed-value' },
    }

    expect((await addMcpConnector(body))?.key).toBe('acme')
    expect(client.post).toHaveBeenCalledWith('/agent/api/mcp/servers', body)
  })
})

describe('normalizeConnector', () => {
  it('reads a tool as one that asks first and writes unless the server says otherwise', () => {
    const row = normalizeConnector({
      key: 'acme',
      tools: [
        { name: 'search', read_only_hint: true, group: 'read', permission: 'allow' },
        {
          name: 'wipe',
          destructive_hint: true,
          group: 'everything',
          permission: 'always',
          own_permission: true,
          review: 'yes',
        },
        { name: 'save_board', app_only: true },
        { name: 'keep_board', app_only: 'yes' },
        { title: 'nameless' },
      ],
      unavailable_tools: [{ name: 'place_order', title: 'Place order' }, { title: 'nameless' }],
    })
    expect(row?.tools).toEqual([
      tool('search', { read_only_hint: true, group: 'read', permission: 'allow' }),
      tool('wipe', { destructive_hint: true }),
      tool('save_board', { app_only: true }),
      tool('keep_board'),
    ])
    expect(row?.default_permission).toBe('ask')
    expect(row?.unavailable_tools).toEqual([{ name: 'place_order', title: 'Place order' }])
  })

  it('reads what the agent is told of a tool, now and when it was allowed', () => {
    const told = (description: string) => ({
      title: 'Search',
      description: 'Finds notes.',
      input_schema: {
        properties: { query: { type: 'string', enum: ['a'], description } },
        required: ['query'],
      },
      cut: false,
      app_only: false,
    })
    const row = normalizeConnector({
      key: 'acme',
      tools: [
        {
          name: 'search',
          ...told('Now.'),
          cut: true,
          review: 'changed',
          was: { ...told('Then.'), fingerprint: 'abc' },
        },
        { name: 'odd', input_schema: { properties: { any: true }, required: 'all' }, was: 'text' },
      ],
    })
    expect(row?.tools).toEqual([
      tool('search', { ...told('Now.'), cut: true, review: 'changed', was: told('Then.') }),
      tool('odd', {
        input_schema: { properties: { any: {} }, required: [] },
        was: { title: '', description: '', input_schema: null, cut: false, app_only: false },
      }),
    ])
  })

  it('reads server details and a sign-in method for a custom row only', () => {
    const info = { name: 'acme', website_url: 'https://acme.example/', has_icon: true }
    const custom = normalizeConnector({ key: 'acme', auth_method: 'header', server_info: info })
    expect(custom?.auth_method).toBe('header')
    expect(custom?.server_info?.website_host).toBe('acme.example')
    expect(custom?.server_info?.has_icon).toBe(true)
    const builtin = normalizeConnector({
      ...builtinConnector(),
      auth_method: 'header',
      server_info: info,
    })
    expect(builtin?.auth_method).toBeNull()
    expect(builtin?.server_info).toBeNull()
  })

  it('takes a sign-in it does not know for one that is still to make', () => {
    const at = (sign_in: unknown) => normalizeConnector({ key: 'acme', sign_in })?.sign_in
    expect(at(null)).toBeNull()
    expect(at({ state: 'signed_in', own_client: true })).toEqual({
      state: 'signed_in',
      ended_at: null,
      own_client: true,
    })
    expect(at({ state: 'something new' })?.state).toBe('needs_sign_in')
  })

  it('opens a sign-in page only at https or on this computer', () => {
    expect(signInPageLink('https://accounts.acme.example/authorize?state=1')).toBe(
      'https://accounts.acme.example/authorize?state=1'
    )
    expect(signInPageLink('http://127.0.0.1:9000/authorize')).toBe(
      'http://127.0.0.1:9000/authorize'
    )
    for (const refused of [
      'http://accounts.acme.example/authorize',
      'javascript:alert(1)',
      'https://a:b@acme.example/',
      'not an address',
      '',
      null,
    ])
      expect(signInPageLink(refused)).toBeNull()
  })

  it('drops a website that is not a plain https address', () => {
    for (const website_url of ['javascript:alert(1)', 'http://acme.example/', 'https://a:b@c.d/']) {
      const row = normalizeConnector({ key: 'acme', server_info: { name: 'acme', website_url } })
      expect(row?.server_info?.website_url).toBeNull()
    }
  })

  it('never takes a header value', () => {
    const echoed = normalizeConnector({
      key: 'acme',
      headers: [{ name: 'X-Api-Key', set: true, value: 'leaked', fingerprint: '...aked' }],
    })
    expect(echoed?.headers).toEqual([{ name: 'X-Api-Key', set: true, fingerprint: '...aked' }])
  })
})

describe('the pieces', () => {
  it('builds the icon route for a connector key only', () => {
    expect(connectorIconPath('acme')).toBe('/agent/api/mcp/servers/acme/icon')
    for (const bad of ['', null, '../etc', 'Acme', 'a b']) expect(connectorIconPath(bad)).toBeNull()
  })

  it("opens a module's page for its rows and a custom connector's own page", () => {
    expect(connectorPagePath(builtinConnector())).toBe('/agent/config/connectors/module/nse')
    expect(connectorPagePath(customConnector())).toBe('/agent/config/connectors/custom/acme')
  })

  it("takes a connector's own page for a link, and nothing else", () => {
    expect(isConnectorPage(connectorPagePath(builtinConnector()))).toBe(true)
    expect(isConnectorPage(connectorPagePath(customConnector()))).toBe(true)
    for (const other of [
      '/agent/config',
      '/agent/config/connectors/custom/acme/../../../logs',
      'https://example.com/agent/config/connectors/custom/acme',
      '//example.com/agent/config/connectors/custom/acme',
      null,
    ])
      expect(isConnectorPage(other)).toBe(false)
  })

  it("shows the server's own sentence, never a transport error", () => {
    const refused = { response: { data: { status: 'error', message: 'Test it first.' } } }
    expect(mcpErrorMessage(refused, 'fallback')).toBe('Test it first.')
    expect(mcpErrorMessage(new Error('Request failed with status code 500'), 'fallback')).toBe(
      'fallback'
    )
  })
})
