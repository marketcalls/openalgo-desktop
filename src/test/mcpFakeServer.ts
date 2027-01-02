import type { Mock } from 'vitest'
import type {
  McpAuthMethod,
  McpConnector,
  McpConnectorAdd,
  McpConnectorCheck,
  McpConnectorEdit,
  McpConnectorPatch,
  McpConnectorsListing,
  McpConnectorTool,
  McpProbe,
  McpSignInChange,
} from '@/api/agentMcp'
import { customConnector, listingOf, TESTED_TOOLS } from './mcpFixtures'

function serverRefusal(status: number, message: string) {
  return Object.assign(new Error(`Request failed with status code ${status}`), {
    response: { status, data: { status: 'error', message } },
  })
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T
}

const SAFE_FINGERPRINT = 'sha256:0123456789ab'

function savedHeaders(headers: Record<string, unknown>) {
  return Object.keys(headers).map((name) => ({ name, set: true, fingerprint: SAFE_FINGERPRINT }))
}

/**
 * The connector routes in memory, as `src-tauri/src/agent/mcp` answers them:
 * a connector is saved on once it answered, an edit clears the test, enabling
 * needs a current passing test, a saved header value stays with its server,
 * and nothing it answers carries a header value.
 */
export class FakeMcpServer {
  rows: McpConnector[]
  mcpEnabled = true
  testTools: McpConnectorTool[] = TESTED_TOOLS
  testOk = true
  /** What a probe of an address finds; `null` refuses it as not an MCP server. */
  probeFinds: McpAuthMethod | null = 'none'

  constructor(rows: McpConnector[]) {
    this.rows = clone(rows)
  }

  private find(key: string): McpConnector {
    const row = this.rows.find((item) => item.key === key)
    if (!row) throw serverRefusal(404, 'That connector is not there any more.')
    return row
  }

  listing(): McpConnectorsListing {
    return listingOf(clone(this.rows), { enabled: this.mcpEnabled })
  }

  probe(url: string): McpProbe {
    if (this.probeFinds === null)
      throw serverRefusal(422, 'This address did not answer as an MCP server.')
    return {
      url,
      host: new URL(url).hostname,
      detected: this.probeFinds,
      registration: this.probeFinds === 'oauth',
      client_credentials: this.probeFinds === 'auto',
      provider: null,
      token_host: null,
      sign_in_refused: null,
      callback: null,
      name: 'Acme MCP',
    }
  }

  /** Test with exactly these settings, then save it on; nothing is saved when it fails. */
  add(body: McpConnectorAdd): McpConnector {
    if (!this.testOk) throw serverRefusal(422, `${body.title} did not answer.`)
    const row = customConnector({
      key: body.title.toLowerCase().replace(/[^a-z0-9]+/g, '_'),
      title: body.title,
      url: body.url,
      host: new URL(body.url).hostname,
      use_for: body.use_for ?? '',
      description: body.description ?? '',
      headers: savedHeaders(body.headers),
      auth_method: body.auth_method,
      enabled: true,
      test_current: true,
      last_test_ok: true,
      tools: clone(this.testTools),
    })
    this.rows.push(row)
    return clone(row)
  }

  changeSignIn(key: string, body: McpSignInChange): McpConnector {
    const row = this.find(key)
    if (!this.testOk) throw serverRefusal(422, `${row.title} refused the connection.`)
    row.auth_method = body.auth_method
    row.headers = savedHeaders(body.headers)
    return clone(row)
  }

  update(key: string, body: McpConnectorEdit): McpConnector {
    const row = this.find(key)
    const keeps = Object.values(body.headers).includes(true)
    if (keeps && new URL(body.url).origin !== new URL(row.url).origin)
      throw serverRefusal(400, 'The new address is on a different server.')
    row.title = body.title
    row.url = body.url
    row.description = body.description
    row.use_for = body.use_for
    row.headers = savedHeaders(body.headers)
    row.enabled = false
    row.test_current = false
    row.last_test_ok = null
    row.last_test_message = null
    return clone(row)
  }

  patch(key: string, body: McpConnectorPatch): McpConnector {
    const row = this.find(key)
    if (body.enabled && row.source === 'custom' && !row.test_current)
      throw serverRefusal(409, `Test ${row.title} and see it pass before switching it on.`)
    if (body.enabled !== undefined) row.enabled = body.enabled
    if (body.show_views !== undefined) row.show_views = body.show_views
    this.setPermissions(row, body)
    return clone(row)
  }

  private setPermissions(row: McpConnector, body: McpConnectorPatch): void {
    if ('tested_at' in body && body.tested_at !== row.last_tested_at)
      throw serverRefusal(409, 'This connector was changed meanwhile. Try again.')
    row.default_permission = body.default_permission ?? row.default_permission
    for (const item of row.tools) {
      const named = body.permissions && item.name in body.permissions
      if (named) item.own_permission = body.permissions?.[item.name] ?? null
      else if (body.default_permission === undefined || item.own_permission !== null) continue
      const chosen = item.own_permission ?? row.default_permission
      if (named && item.own_permission === 'allow' && item.locked)
        throw serverRefusal(409, `${item.name} cannot be set to Allow.`)
      item.permission = chosen === 'allow' && item.locked ? 'ask' : chosen
      if (item.permission === 'allow') item.review = null
    }
  }

  remove(key: string): void {
    this.find(key)
    this.rows = this.rows.filter((item) => item.key !== key)
  }

  test(key: string): McpConnectorCheck[] {
    const row = this.find(key)
    const message = this.testOk
      ? `Connected to ${row.title}. It offers ${this.testTools.length} tools.`
      : `${row.title} did not answer.`
    row.last_test_ok = this.testOk
    row.test_current = this.testOk
    row.last_test_message = message
    if (row.source === 'custom' && this.testOk) row.tools = clone(this.testTools)
    return [{ key, ok: this.testOk, message }]
  }
}

export interface McpApiMocks {
  getMcpConnectors: Mock
  probeMcpServer: Mock
  addMcpConnector: Mock
  changeMcpSignIn: Mock
  updateMcpConnector: Mock
  patchMcpConnector: Mock
  deleteMcpConnector: Mock
  testMcpConnector: Mock
}

export function wireMcpApi(api: McpApiMocks, server: FakeMcpServer): void {
  for (const fn of Object.values(api)) fn.mockReset()
  api.getMcpConnectors.mockImplementation(async () => server.listing())
  api.probeMcpServer.mockImplementation(async (url: string) => server.probe(url))
  api.addMcpConnector.mockImplementation(async (body: McpConnectorAdd) => server.add(body))
  api.changeMcpSignIn.mockImplementation(async (key: string, body: McpSignInChange) =>
    server.changeSignIn(key, body)
  )
  api.updateMcpConnector.mockImplementation(async (key: string, body: McpConnectorEdit) =>
    server.update(key, body)
  )
  api.patchMcpConnector.mockImplementation(async (key: string, body: McpConnectorPatch) =>
    server.patch(key, body)
  )
  api.deleteMcpConnector.mockImplementation(async (key: string) => server.remove(key))
  api.testMcpConnector.mockImplementation(async (key: string) => server.test(key))
}
