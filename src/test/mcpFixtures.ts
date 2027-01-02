import type {
  McpConnector,
  McpConnectorsListing,
  McpConnectorTool,
  McpModule,
} from '@/api/agentMcp'

export const NSE_DISCLAIMER =
  'NSE provides this data for informational and educational purposes, not for real-time trading, commercial deployment, or training AI models.'

export function tool(name: string, overrides: Partial<McpConnectorTool> = {}): McpConnectorTool {
  return {
    name,
    title: '',
    description: '',
    input_schema: null,
    cut: false,
    app_only: false,
    read_only_hint: null,
    destructive_hint: null,
    access: null,
    group: 'write',
    permission: 'ask',
    own_permission: null,
    locked: null,
    review: null,
    was: null,
    ...overrides,
  }
}

function readTools(names: string[]): McpConnectorTool[] {
  return names.map((name) => tool(name, { access: 'read', group: 'read', permission: 'allow' }))
}

export function builtinConnector(overrides: Partial<McpConnector> = {}): McpConnector {
  return {
    key: 'nse_bhavcopy',
    source: 'builtin',
    title: 'NSE bhavcopy',
    description: 'End-of-day prices and volumes for NSE cash market stocks.',
    use_for: 'NSE end-of-day history.',
    url: 'https://mcp.nseindia.in/bhavcopy/cm/mcp',
    host: 'mcp.nseindia.in',
    enabled: true,
    status: 'available',
    status_message: null,
    vendor: 'National Stock Exchange of India Limited',
    module_slug: 'nse',
    headers: [],
    tools: readTools(['get_stock_history', 'get_52_week_high_low', 'nse_lookup_symbol']),
    default_permission: 'allow',
    unavailable_tools: [],
    has_views: false,
    show_views: true,
    last_test_ok: null,
    last_tested_at: null,
    last_test_message: null,
    test_current: false,
    auth_method: null,
    sign_in: null,
    server_info: null,
    ...overrides,
  }
}

export function nseCashMarket(overrides: Partial<McpConnector> = {}): McpConnector {
  return builtinConnector({
    key: 'nse_cm_market',
    title: 'NSE cash market',
    description: 'A live snapshot of the NSE cash market, delayed by 1 to 3 minutes.',
    url: 'https://mcp.nseindia.in/cmmkt/mcp',
    tools: readTools(['cm_get_stock_quote', 'cm_get_live_gainers']),
    ...overrides,
  })
}

export function customConnector(overrides: Partial<McpConnector> = {}): McpConnector {
  return {
    key: 'acme',
    source: 'custom',
    title: 'Acme research',
    description: 'Research notes.',
    use_for: '',
    url: 'https://mcp.acme.example/mcp',
    host: 'mcp.acme.example',
    enabled: false,
    status: 'available',
    status_message: null,
    vendor: null,
    module_slug: null,
    headers: [{ name: 'X-Api-Key', set: true, fingerprint: '...wxyz sha256:0123456789ab' }],
    tools: [],
    default_permission: 'allow',
    unavailable_tools: [],
    has_views: false,
    show_views: true,
    last_test_ok: null,
    last_tested_at: null,
    last_test_message: null,
    test_current: false,
    auth_method: 'header',
    sign_in: null,
    server_info: null,
    ...overrides,
  }
}

export const TESTED_TOOLS: McpConnectorTool[] = [
  tool('search_notes', {
    description: 'Search the notes.',
    read_only_hint: true,
    group: 'read',
    permission: 'allow',
  }),
  tool('save_note', { description: 'Save a note.' }),
]

function nseModule(): McpModule {
  return {
    slug: 'nse',
    name: 'NSE India',
    vendor: 'National Stock Exchange of India Limited',
    summary: 'End-of-day and live market data from NSE.',
    description: 'Public NSE data.',
    highlights: [{ title: 'Bhavcopy', text: 'Prices of every session.' }],
    category: 'market-data',
    homepage: 'https://www.nseindia.com/',
    version: '1.0.0',
    terms_url: 'https://www.nseindia.com/static/nse-terms-of-use',
    privacy_url: null,
    data_disclaimer: NSE_DISCLAIMER,
    keys: ['nse_bhavcopy', 'nse_cm_market'],
    hosts: ['mcp.nseindia.in'],
  }
}

export function listingOf(
  servers: McpConnector[],
  overrides: Partial<McpConnectorsListing> = {}
): McpConnectorsListing {
  const modules = servers.some((server) => server.module_slug === 'nse') ? [nseModule()] : []
  return { enabled: true, servers, modules, max_custom: 20, ...overrides }
}
