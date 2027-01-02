/**
 * Wire contract for the MCP connector routes under `/agent/api/mcp`.
 *
 * The types in this file are the exact JSON the backend sends and accepts for
 * the Connectors section of /agent/config. Every route is session
 * authenticated and CSRF checked. A failure answers
 * `{status: 'error', message}`, where `message` is a sentence for the trader.
 *
 * | Call                | Route                                        | Body                | Answer                          |
 * | ------------------- | -------------------------------------------- | ------------------- | ------------------------------- |
 * | getMcpConnectors    | GET    /agent/api/mcp                        |                     | McpConnectorsListing, flat      |
 * | probeMcpServer      | POST   /agent/api/mcp/probe                  | `{url}`             | `{data: McpProbe}`; 422 when it is not an MCP server; saves nothing |
 * | addMcpConnector     | POST   /agent/api/mcp/servers                | McpConnectorAdd     | `{data: McpConnector}`, tested and on; 422 with nothing saved |
 * | startNewMcpSignIn   | POST   /agent/api/mcp/sign-ins               | McpConnectorAdd     | `{data: McpSignInStatus}`; nothing saved yet |
 * | startMcpSignIn      | POST   /agent/api/mcp/servers/<key>/sign-in  |                     | `{data: McpSignInStatus}`; 409 when the row cannot sign in |
 * | getMcpSignIn        | GET    /agent/api/mcp/sign-ins/<flow_id>     |                     | `{data: McpSignInStatus}`; 404 for another session's sign-in |
 * | finishMcpSignIn     | POST   /agent/api/mcp/sign-ins/<flow_id>     |                     | `{data: McpConnector}`; 409 or 422 with nothing saved |
 * | cancelMcpSignIn     | DELETE /agent/api/mcp/sign-ins/<flow_id>     |                     | `{data: McpSignInStatus}`       |
 * | signOutMcpConnector | POST   /agent/api/mcp/servers/<key>/sign-out |                     | `{data: McpConnector}`          |
 * | changeMcpSignIn     | PUT    /agent/api/mcp/servers/<key>/auth     | McpSignInChange     | `{data: McpConnector}`; 422 with nothing changed |
 * | updateMcpConnector  | PUT    /agent/api/mcp/servers/<key>          | McpConnectorEdit    | `{data: McpConnector}`; 409 for builtin rows |
 * | patchMcpConnector   | PATCH  /agent/api/mcp/servers/<key>          | McpConnectorPatch   | `{data: McpConnector}`          |
 * | deleteMcpConnector  | DELETE /agent/api/mcp/servers/<key>          |                     | `{}`; 409 for builtin rows      |
 * | testMcpConnector    | POST   /agent/api/mcp/test                   | `{server}`          | `{results: McpConnectorCheck[]}` |
 * | connectorIconPath   | GET    /agent/api/mcp/servers/<key>/icon     |                     | the icon a custom server sent, sandboxed |
 *
 * The global switch is `mcp_enabled` on the agent settings, written through
 * `updateSettings` in `./agent`.
 *
 * Desktop: a connector's reviewed vendor modules (with their logos and keys)
 * are not here yet. One set of sign-in routes serves a
 * connector that is saved and one being added; the trader confirms a sign-in
 * here (`finishMcpSignIn`) and not on a page of the browser; OpenAlgo
 * publishes no client document of its own.
 *
 * Security invariants of this contract:
 *
 * - A header value travels only from the browser to the server: in an add, an
 *   edit or a change of sign-in. No answer carries one. A listing names each
 *   header, says whether a value is saved, and may carry the server's
 *   display-safe fingerprint.
 * - A client secret travels the same one way. A sign-in's tokens never reach
 *   this page: `sign_in` says only whether there is one.
 * - A sign-in's page opens only when it is https, or on this computer.
 * - In an edit, a header value of `true` keeps the saved value; a saved header
 *   left out of the map is deleted with its value. A saved value is never
 *   kept for an address on another server: the server refuses such an edit.
 * - Permissions come from the server: each tool's `permission` is what a call
 *   does now, and `locked` is why it can never be `allow`. Desktop: a tool its
 *   service does not mark as only reading is locked too, and `review` says why
 *   an Allow does not hold for a tool that is new or was changed since. A
 *   trading action is never in `tools`, only in `unavailable_tools`.
 * - A custom server's icon is fetched only from OpenAlgo's icon route.
 * - A custom server's own name, description and website are plain text; its
 *   website is a link only when it is https.
 */

import { agentQueryKeys } from './agent'
import { webClient } from './client'

/** Built in (NSE), or one the trader added. */
export type McpConnectorSource = 'builtin' | 'custom'

/** `unavailable` while its last call or its last test failed. */
export type McpConnectorStatus = 'available' | 'unavailable'

/** What the agent may do with a tool: call it, call it once the trader approved it, or never. */
export type McpPermission = 'allow' | 'ask' | 'block'

export const MCP_PERMISSIONS: readonly McpPermission[] = ['allow', 'ask', 'block']

/** One argument of a tool as the agent is told of it. Every value is the service's own. */
export interface McpToolArgument {
  type?: unknown
  enum?: unknown
  default?: unknown
  minimum?: unknown
  maximum?: unknown
  format?: unknown
  description?: string
}

/** Desktop: a tool's words as the agent is given them. */
export interface McpToolText {
  /** The manifest's or the server's display title, else "". */
  title: string
  description: string
  /** Null when nothing was read from its service yet, or it is too long to show. */
  input_schema: {
    properties?: Record<string, McpToolArgument>
    required?: string[]
  } | null
  /** A description was longer than the agent is given. */
  cut: boolean
  /** Its service keeps it for its own page in the chat, so the agent is not told of it. */
  app_only: boolean
}

export interface McpConnectorTool extends McpToolText {
  name: string
  /** The server's own `readOnlyHint` from the last test. A label only; null when it said nothing. */
  read_only_hint: boolean | null
  /** The server's own `destructiveHint`: true labels the tool as one that deletes or overwrites. */
  destructive_hint: boolean | null
  /** Builtin rows: the access the review gave it. */
  access: 'read' | null
  /** Which list it is shown in. Never sets a permission. */
  group: 'read' | 'write'
  /** What calling it does now. */
  permission: McpPermission
  /** Its own setting; null while it takes the connector's default. */
  own_permission: McpPermission | null
  /** Why it always asks first and can never be allowed, else null. */
  locked: string | null
  /** Desktop: why a tool set to Allow asks first until it is allowed again, else null. */
  review: 'new' | 'changed' | null
  /** Desktop: a changed tool's words as the trader allowed them, when they were kept. */
  was: McpToolText | null
}

/** A tool the server lists that reads as an order or money action: never offered or called. */
export interface McpUnavailableTool {
  name: string
  title: string
}

/** What a custom server said about itself at its last passing test. Plain text, never markup. */
export interface McpServerInfo {
  name: string
  title: string
  version: string
  description: string
  /** https only; null otherwise. */
  website_url: string | null
  website_host: string | null
  /** An icon is served at `connectorIconPath(key)`. */
  has_icon: boolean
}

/** How a custom connector proves who it is. */
export type McpAuthMethod = 'oauth' | 'auto' | 'header' | 'none'

/** Desktop: where a connector's sign-in is. Never a token. */
export interface McpConnectorSignIn {
  state: 'needs_sign_in' | 'signed_in' | 'expired'
  /** When it stopped working, ISO 8601. */
  ended_at: string | null
  /** The trader's own OAuth client is saved for it. */
  own_client: boolean
}

/** An OAuth client the trader created at the service. */
export interface McpOwnClient {
  id: string
  secret?: string
}

/** One header a connector sends. Never carries the value. */
export interface McpSavedHeader {
  name: string
  /** True when a value is stored for it. */
  set: boolean
  /** Display safe, never the value; null when none is stored or the server sends none. */
  fingerprint: string | null
  /** Never present. Declared so nothing can put a value on a saved header. */
  value?: never
}

export interface McpConnector {
  /** The name the model uses for the server. Immutable. */
  key: string
  source: McpConnectorSource
  /** Plain-text name, shown as is. */
  title: string
  description: string
  /** When the model should use it. Custom rows carry what the trader typed. */
  use_for: string
  url: string
  /** The host name of `url`. */
  host: string
  enabled: boolean
  status: McpConnectorStatus
  /** The sentence shown while unavailable, or null. */
  status_message: string | null
  /** Builtin rows: the data owner, such as NSE. */
  vendor: string | null
  /** Builtin rows: the module's slug, which names its page. */
  module_slug: string | null
  /** Custom rows: every header sent. */
  headers: McpSavedHeader[]
  /** Builtin rows: the reviewed tools. Custom rows: the tools the last test listed, trading actions left out. */
  tools: McpConnectorTool[]
  /** The permission of a tool with none of its own. */
  default_permission: McpPermission
  /** Tools the last test listed that read as a trading or money action. */
  unavailable_tools: McpUnavailableTool[]
  /** A tool its last test listed ships its own view (MCP Apps). */
  has_views: boolean
  /** "Show its views in chat": on unless the trader switched it off. */
  show_views: boolean
  /** Null before the first test. */
  last_test_ok: boolean | null
  /** ISO 8601, or null before the first test. */
  last_tested_at: string | null
  last_test_message: string | null
  /** The last test passed against the current URL and headers, so the row may be switched on. */
  test_current: boolean
  /** Custom rows: how it signs in. Null for builtin rows. */
  auth_method: McpAuthMethod | null
  /** Its sign-in, for one that signs in with `oauth` or `auto`. */
  sign_in: McpConnectorSignIn | null
  /** Custom rows: what its server said about itself. Null for builtin rows. */
  server_info: McpServerInfo | null
}

export interface McpModuleHighlight {
  title: string
  text: string
}

/** A bundled connector module, for its card and page. Plain text only. */
export interface McpModule {
  slug: string
  /** The connector's name; the vendor's when the manifest gives none. */
  name: string
  vendor: string
  summary: string
  description: string
  highlights: McpModuleHighlight[]
  category: string | null
  /** https only. */
  homepage: string | null
  version: string
  terms_url: string | null
  privacy_url: string | null
  data_disclaimer: string | null
  /** Its servers' keys, in manifest order. */
  keys: string[]
  hosts: string[]
}

export interface McpConnectorsListing {
  /** The global switch, `mcp_enabled`. */
  enabled: boolean
  /** Builtin rows first, then custom rows. */
  servers: McpConnector[]
  modules: McpModule[]
  /** The most custom connectors the server keeps. */
  max_custom: number
}

/** What an address offers, before anything is saved. */
export interface McpProbe {
  url: string
  host: string
  /** `header` when the server refused a call and names no sign-in OpenAlgo can use. */
  detected: McpAuthMethod
  /** OpenAlgo can register itself at its sign-in. */
  registration: boolean
  /** It gives apps their own access with a client ID and secret. */
  client_credentials: boolean
  /** The host the trader signs in at. */
  provider: string | null
  /** The host that gets the code, or a client ID and secret, and gives the access. */
  token_host: string | null
  /** Why the sign-in the server describes is not used. */
  sign_in_refused: string | null
  /** OpenAlgo's return address, which an OAuth client of the trader's has to name. */
  callback: string | null
  /** The server's own name, else its host. */
  name: string
}

/** A new custom connector, tested before it is saved. */
export interface McpConnectorAdd {
  url: string
  title: string
  description?: string
  use_for?: string
  /** Header name to value. With `header`, one of them carries the key. */
  headers: Record<string, string>
  auth_method: McpAuthMethod
  /** The trader's own OAuth client, or the one Auto-connect uses. */
  client?: McpOwnClient
}

/** A new way for a custom connector to sign in, kept only once it works. */
export interface McpSignInChange {
  auth_method: McpAuthMethod
  /** Header name to a new value, or `true` to keep the saved one. */
  headers: Record<string, string | true>
  client?: McpOwnClient
}

const SIGN_IN_STATES = [
  'waiting',
  'returned',
  'finishing',
  'succeeded',
  'failed',
  'cancelled',
  'expired',
] as const

export type McpSignInState = (typeof SIGN_IN_STATES)[number]

/** One sign-in, for the session that started it. */
export interface McpSignInStatus {
  flow_id: string
  state: McpSignInState
  /** The page to open, while it waits for the browser. */
  authorization_url: string | null
  /** The host the trader signs in at. */
  provider: string
  /** The host the code goes to once the trader presses Connect. */
  token_host: string
  message: string | null
}

/** An edit of a custom connector. Clears its test, so it has to pass again before it can be switched on. */
export interface McpConnectorEdit {
  title: string
  url: string
  description: string
  use_for: string
  /** Header name to a new value, or `true` to keep the saved one. A saved header left out is deleted. */
  headers: Record<string, string | true>
}

export interface McpConnectorPatch {
  /** Switching a custom row on is refused unless `test_current`. */
  enabled?: boolean
  default_permission?: McpPermission
  /** "Show its views in chat". */
  show_views?: boolean
  /** Tool name to a permission, or null to put it back on the default. Tools left out keep theirs. */
  permissions?: Record<string, McpPermission | null>
  /** Desktop: `last_tested_at` of the list the permissions were chosen from; refused once another test ran. */
  tested_at?: string | null
}

/** The outcome of one connection test. A failure is `ok: false`, not an HTTP error. */
export interface McpConnectorCheck {
  key: string
  ok: boolean
  /** A sentence for the trader, with any header value redacted. */
  message: string
}

/** The model-facing key rule, `^[a-z][a-z0-9_]{1,31}$`. */
export const MCP_KEY_PATTERN = /^[a-z][a-z0-9_]{1,31}$/

const MAX_CUSTOM_CONNECTORS = 20

/** A module slug, as the module validator accepts it. */
const MODULE_SLUG = /^[a-z][a-z0-9]{1,23}$/

const MCP_BASE = '/agent/api/mcp'

function serverUrl(key: string): string {
  return `${MCP_BASE}/servers/${encodeURIComponent(key)}`
}

/** The icon route for a custom connector key, or null for anything that is not one. */
export function connectorIconPath(key: string | null | undefined): string | null {
  return key && MCP_KEY_PATTERN.test(key) ? `${MCP_BASE}/servers/${key}/icon` : null
}

export type ConnectorPageKind = 'module' | 'custom'

/** A connector's page in Agent settings: its module's page, or its own for a custom one. */
export function connectorPagePath(
  connector: Pick<McpConnector, 'source' | 'key' | 'module_slug'>
): string {
  if (connector.source !== 'custom' && connector.module_slug)
    return `/agent/config/connectors/module/${connector.module_slug}`
  return `/agent/config/connectors/custom/${connector.key}`
}

/** A path the chat or the Inbox may link to: a connector's page, and nothing else. */
const CONNECTOR_PAGE = /^\/agent\/config\/connectors\/(?:module|custom)\/[a-z][a-z0-9_]{1,31}$/

export function isConnectorPage(path: unknown): path is string {
  return typeof path === 'string' && CONNECTOR_PAGE.test(path)
}

type Raw = Record<string, unknown>

function record(value: unknown): Raw {
  return value && typeof value === 'object' && !Array.isArray(value) ? (value as Raw) : {}
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function textOrNull(value: unknown): string | null {
  return typeof value === 'string' && value.trim() ? value : null
}

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string')
    : []
}

function booleanOrNull(value: unknown): boolean | null {
  return typeof value === 'boolean' ? value : null
}

function permissionOrNull(value: unknown): McpPermission | null {
  return MCP_PERMISSIONS.find((permission) => permission === value) ?? null
}

/** A tool's arguments as the agent is told of them, or null where the server sent none. */
function normalizeSchema(value: unknown): McpToolText['input_schema'] {
  if (!value || typeof value !== 'object') return null
  const raw = record(value)
  const properties = Object.entries(record(raw.properties)).map(([name, argument]) => {
    const { description, ...facts } = record(argument)
    return [name, { ...facts, ...(text(description) ? { description: text(description) } : {}) }]
  })
  return { properties: Object.fromEntries(properties), required: strings(raw.required) }
}

function normalizeToolText(value: unknown): McpToolText {
  const raw = record(value)
  return {
    title: text(raw.title),
    description: text(raw.description),
    input_schema: normalizeSchema(raw.input_schema),
    cut: raw.cut === true,
    app_only: raw.app_only === true,
  }
}

function normalizeTool(value: unknown): McpConnectorTool | null {
  const raw = record(value)
  const name = text(raw.name)
  if (!name) return null
  return {
    ...normalizeToolText(raw),
    name,
    read_only_hint: booleanOrNull(raw.read_only_hint),
    destructive_hint: booleanOrNull(raw.destructive_hint),
    access: raw.access === 'read' ? 'read' : null,
    group: raw.group === 'read' ? 'read' : 'write',
    permission: permissionOrNull(raw.permission) ?? 'ask',
    own_permission: permissionOrNull(raw.own_permission),
    locked: textOrNull(raw.locked),
    review: raw.review === 'new' || raw.review === 'changed' ? raw.review : null,
    was: raw.was ? normalizeToolText(raw.was) : null,
  }
}

function normalizeUnavailable(value: unknown): McpUnavailableTool[] {
  if (!Array.isArray(value)) return []
  return value.flatMap((entry) => {
    const raw = record(entry)
    const name = text(raw.name)
    return name ? [{ name, title: text(raw.title) }] : []
  })
}

const LOOPBACK: ReadonlySet<string> = new Set(['localhost', '127.0.0.1', '[::1]'])

/** A sign-in page that may be opened: https, or a service on this computer. */
export function signInPageLink(value: string | null | undefined): string | null {
  if (!value) return null
  try {
    const url = new URL(value)
    const safe =
      url.protocol === 'https:' || (url.protocol === 'http:' && LOOPBACK.has(url.hostname))
    return safe && !url.username && !url.password ? url.href : null
  } catch {
    return null
  }
}

/** An https address with no user name or password in it, else null. */
function httpsLink(value: string | null | undefined): string | null {
  if (!value) return null
  try {
    const url = new URL(value)
    return url.protocol === 'https:' && !url.username && !url.password ? url.href : null
  } catch {
    return null
  }
}

function normalizeServerInfo(value: unknown): McpServerInfo | null {
  if (!value || typeof value !== 'object') return null
  const raw = record(value)
  const website = httpsLink(textOrNull(raw.website_url))
  return {
    name: text(raw.name),
    title: text(raw.title),
    version: text(raw.version),
    description: text(raw.description),
    website_url: website,
    website_host: website ? (textOrNull(raw.website_host) ?? new URL(website).hostname) : null,
    has_icon: raw.has_icon === true,
  }
}

function normalizeAuthMethod(value: unknown): McpAuthMethod | null {
  return value === 'oauth' || value === 'auto' || value === 'header' || value === 'none'
    ? value
    : null
}

/** A sign-in that is not known to work is one to make. */
function normalizeConnectorSignIn(value: unknown): McpConnectorSignIn | null {
  if (!value || typeof value !== 'object') return null
  const raw = record(value)
  return {
    state: raw.state === 'signed_in' || raw.state === 'expired' ? raw.state : 'needs_sign_in',
    ended_at: textOrNull(raw.ended_at),
    own_client: raw.own_client === true,
  }
}

function normalizeTools(value: unknown): McpConnectorTool[] {
  return Array.isArray(value)
    ? value.map(normalizeTool).filter((tool): tool is McpConnectorTool => tool !== null)
    : []
}

function normalizeHeaders(value: unknown): McpSavedHeader[] {
  if (!Array.isArray(value)) return []
  return value.flatMap((entry) => {
    const header = record(entry)
    const name = text(header.name)
    if (!name) return []
    return [{ name, set: header.set === true, fingerprint: textOrNull(header.fingerprint) }]
  })
}

export function normalizeConnector(value: unknown): McpConnector | null {
  const raw = record(value)
  const key = text(raw.key)
  if (!key) return null
  const source = raw.source === 'builtin' ? 'builtin' : 'custom'
  return {
    key,
    source,
    title: text(raw.title) || key,
    description: text(raw.description),
    use_for: text(raw.use_for),
    url: text(raw.url),
    host: text(raw.host),
    enabled: raw.enabled === true,
    status: raw.status === 'unavailable' ? 'unavailable' : 'available',
    status_message: textOrNull(raw.status_message),
    vendor: textOrNull(raw.vendor),
    module_slug: source === 'custom' ? null : textOrNull(raw.module_slug),
    headers: normalizeHeaders(raw.headers),
    tools: normalizeTools(raw.tools),
    default_permission: permissionOrNull(raw.default_permission) ?? 'ask',
    unavailable_tools: normalizeUnavailable(raw.unavailable_tools),
    has_views: raw.has_views === true,
    show_views: raw.show_views !== false,
    last_test_ok: booleanOrNull(raw.last_test_ok),
    last_tested_at: textOrNull(raw.last_tested_at),
    last_test_message: textOrNull(raw.last_test_message),
    test_current: raw.test_current === true,
    auth_method: source === 'custom' ? normalizeAuthMethod(raw.auth_method) : null,
    sign_in: source === 'custom' ? normalizeConnectorSignIn(raw.sign_in) : null,
    server_info: source === 'custom' ? normalizeServerInfo(raw.server_info) : null,
  }
}

function normalizeHighlights(value: unknown): McpModuleHighlight[] {
  if (!Array.isArray(value)) return []
  return value.flatMap((entry) => {
    const item = record(entry)
    const title = text(item.title)
    return title ? [{ title, text: text(item.text) }] : []
  })
}

function normalizeModule(value: unknown): McpModule | null {
  const raw = record(value)
  const slug = text(raw.slug)
  if (!MODULE_SLUG.test(slug)) return null
  return {
    slug,
    name: text(raw.name) || text(raw.vendor) || slug,
    vendor: text(raw.vendor),
    summary: text(raw.summary),
    description: text(raw.description),
    highlights: normalizeHighlights(raw.highlights),
    category: textOrNull(raw.category),
    homepage: httpsLink(textOrNull(raw.homepage)),
    version: text(raw.version),
    terms_url: httpsLink(textOrNull(raw.terms_url)),
    privacy_url: httpsLink(textOrNull(raw.privacy_url)),
    data_disclaimer: textOrNull(raw.data_disclaimer),
    keys: strings(raw.keys),
    hosts: strings(raw.hosts),
  }
}

const SOURCE_ORDER: Record<McpConnectorSource, number> = { builtin: 0, custom: 1 }

export async function getMcpConnectors(): Promise<McpConnectorsListing> {
  const response = await webClient.get<Raw>(MCP_BASE)
  const listing = record(response.data)
  const servers = (Array.isArray(listing.servers) ? listing.servers : [])
    .map(normalizeConnector)
    .filter((connector): connector is McpConnector => connector !== null)
    .map((connector, index) => ({ connector, index }))
    .sort(
      (a, b) =>
        SOURCE_ORDER[a.connector.source] - SOURCE_ORDER[b.connector.source] || a.index - b.index
    )
    .map(({ connector }) => connector)
  const maxCustom = listing.max_custom
  const modules = (Array.isArray(listing.modules) ? listing.modules : [])
    .map(normalizeModule)
    .filter((module): module is McpModule => module !== null)
  return {
    enabled: listing.enabled === true,
    servers,
    modules,
    max_custom:
      typeof maxCustom === 'number' && Number.isInteger(maxCustom) && maxCustom >= 0
        ? maxCustom
        : MAX_CUSTOM_CONNECTORS,
  }
}

function connectorFrom(body: unknown): McpConnector | null {
  return normalizeConnector(record(body).data)
}

/** What an address offers. Saves nothing. */
export async function probeMcpServer(url: string): Promise<McpProbe> {
  const response = await webClient.post(`${MCP_BASE}/probe`, { url })
  const raw = record(record(response.data).data)
  return {
    url: text(raw.url),
    host: text(raw.host),
    detected: normalizeAuthMethod(raw.detected) ?? 'none',
    registration: raw.registration === true,
    client_credentials: raw.client_credentials === true,
    provider: textOrNull(raw.provider),
    token_host: textOrNull(raw.token_host),
    sign_in_refused: textOrNull(raw.sign_in_refused),
    callback: textOrNull(raw.callback),
    name: text(raw.name) || text(raw.host),
  }
}

/** Add a connector that signs in with a key or not at all: tested first, then saved on. */
export async function addMcpConnector(body: McpConnectorAdd): Promise<McpConnector | null> {
  const response = await webClient.post(`${MCP_BASE}/servers`, body)
  return connectorFrom(response.data)
}

function signInFrom(body: unknown): McpSignInStatus {
  const raw = record(record(body).data)
  return {
    flow_id: text(raw.flow_id),
    state: SIGN_IN_STATES.find((state) => state === raw.state) ?? 'failed',
    authorization_url: signInPageLink(textOrNull(raw.authorization_url)),
    provider: text(raw.provider),
    token_host: text(raw.token_host),
    message: textOrNull(raw.message),
  }
}

function signInUrl(flowId: string): string {
  return `${MCP_BASE}/sign-ins/${encodeURIComponent(flowId)}`
}

/** Sign in to a connector before it is saved. Open `authorization_url` in a new tab. */
export async function startNewMcpSignIn(body: McpConnectorAdd): Promise<McpSignInStatus> {
  return signInFrom((await webClient.post(`${MCP_BASE}/sign-ins`, body)).data)
}

/** Sign in to a saved connector, or reconnect it. Auto-connect is done at once. */
export async function startMcpSignIn(key: string): Promise<McpSignInStatus> {
  return signInFrom((await webClient.post(`${serverUrl(key)}/sign-in`)).data)
}

export async function getMcpSignIn(flowId: string): Promise<McpSignInStatus> {
  return signInFrom((await webClient.get(signInUrl(flowId))).data)
}

/** Connect once the browser came back: the sign-in is completed, tested and saved. */
export async function finishMcpSignIn(flowId: string): Promise<McpConnector | null> {
  return connectorFrom((await webClient.post(signInUrl(flowId))).data)
}

export async function cancelMcpSignIn(flowId: string): Promise<void> {
  await webClient.delete(signInUrl(flowId))
}

export async function signOutMcpConnector(key: string): Promise<void> {
  await webClient.post(`${serverUrl(key)}/sign-out`)
}

/** Change how a custom connector signs in, once the new way works. */
export async function changeMcpSignIn(
  key: string,
  body: McpSignInChange
): Promise<McpConnector | null> {
  const response = await webClient.put(`${serverUrl(key)}/auth`, body)
  return connectorFrom(response.data)
}

export async function updateMcpConnector(
  key: string,
  body: McpConnectorEdit
): Promise<McpConnector | null> {
  const response = await webClient.put(serverUrl(key), body)
  return connectorFrom(response.data)
}

export async function patchMcpConnector(
  key: string,
  body: McpConnectorPatch
): Promise<McpConnector | null> {
  const response = await webClient.patch(serverUrl(key), body)
  return connectorFrom(response.data)
}

export async function deleteMcpConnector(key: string): Promise<void> {
  await webClient.delete(serverUrl(key))
}

function normalizeCheck(value: unknown): McpConnectorCheck | null {
  const raw = record(value)
  const key = text(raw.key)
  return key ? { key, ok: raw.ok === true, message: text(raw.message) } : null
}

/** Test one connector. Records the result on its row. */
export async function testMcpConnector(key: string): Promise<McpConnectorCheck[]> {
  const response = await webClient.post<Raw>(`${MCP_BASE}/test`, { server: key })
  const results = record(response.data).results
  return (Array.isArray(results) ? results : [])
    .map(normalizeCheck)
    .filter((check): check is McpConnectorCheck => check !== null)
}

/** The server's own sentence for a failed call, else `fallback`; never a transport error or status code. */
export function mcpErrorMessage(error: unknown, fallback: string): string {
  const message = (error as { response?: { data?: { message?: unknown } } } | null | undefined)
    ?.response?.data?.message
  return typeof message === 'string' && message.trim() ? message : fallback
}

export const mcpQueryKeys = {
  list: () => agentQueryKeys.mcp(),
  signIn: (flowId: string) => [...agentQueryKeys.all, 'mcp-sign-in', flowId] as const,
  probe: (url: string) => [...agentQueryKeys.all, 'mcp-probe', url] as const,
}
