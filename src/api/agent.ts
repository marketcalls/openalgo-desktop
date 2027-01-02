// api/agent.ts
// Agent module API: the setup gate, the model registry, settings and
// conversations under /agent/api.
//
// Every route here is session authenticated and CSRF protected, so all of them
// go through webClient. There is no API-key surface for this module.
//
// The streaming turn is deliberately absent. `POST /agent/api/chat/stream` and
// `/chat/confirm` answer Server-Sent Events, which axios cannot read
// incrementally, so they live in lib/agent/stream.ts as a fetch plus a
// ReadableStream reader. The types both files need (ChatMessage, ToolCall,
// Usage, ConfirmRequirement) are declared and exported here.
//
// Two backend rules shape these types:
//
//   * Every route answers an envelope, `{status: 'success', ...}` on the way
//     out and `{status: 'error', message}` on the way back. The payload sits
//     under `data` on most routes; `status` and the test result are flat.
//   * A secret is never returned, not masked and not partial. A model row
//     carries a presence boolean and a fingerprint, which is why AgentModel has
//     no key field and why the write payloads carry `api_key` and the read type
//     does not.

import { webClient } from './client'

// =============================================================================
// Vocabularies
// =============================================================================

/** The five provider kinds `ag_provider_model.provider_kind` accepts. */
export type ProviderKind = 'openai' | 'anthropic' | 'ollama' | 'openai_compatible' | 'litellm'

/** Reasoning effort, per model and optionally per run. */
export type ReasoningEffort = 'off' | 'low' | 'medium' | 'high'

/**
 * Which surface a conversation belongs to: the chat page, the chart panel, or
 * the spoken one. `voice` is a third surface on the same agent, not a second
 * agent, and it narrows the toolkits it reaches rather than widening them.
 */
export type AgentSurface = 'chat' | 'chart' | 'voice'

/** Where a submitted key is stored: shared by the provider, or for one model. */
export type ApiKeyScope = 'provider' | 'model'

/** A message role as `ag_message.role` records it. */
export type MessageRole = 'user' | 'assistant' | 'system' | 'tool' | 'compaction'

/** Severity of a notice frame shown beside the conversation. */
export type NoticeLevel = 'info' | 'warning' | 'error'

/** Which layer failed, so the client can suggest the right fix. */
export type ErrorKind =
  | 'config'
  | 'input'
  | 'provider'
  | 'tool'
  | 'internal'
  /** Desktop only: refused because too many answers, or this chat's own, are running. */
  | 'busy'

/** What a paused tool call is waiting for. */
export type RequirementKind = 'confirmation' | 'user_input' | 'external_execution'

/** Why a run ended. A paused run ends on a confirm frame and sends no done. */
export type DoneReason = 'stop' | 'cancelled' | 'incomplete'

// =============================================================================
// Status
// =============================================================================

export interface AgentStatus {
  /** True only for an enabled default model whose credential test passed. */
  configured: boolean
  model_count: number
  default_model_id: number | null
  /** The operator's database setting, not a per-session request. */
  trading_enabled: boolean
  /** False when the optional agno package is not installed on the server. */
  agent_available: boolean
  /** False when no OpenAlgo API key exists, so no tool can reach the platform. */
  has_openalgo_api_key: boolean
  /**
   * Desktop (decision 11): whether a ChatGPT plan is signed in. The web's
   * server sends it too; its type left it out.
   */
  chatgpt_authorised: boolean
}

// =============================================================================
// Catalog
//
// Read from LiteLLM's own in-package data at request time. There is no catalog
// table and no generated frontend constant, so bumping litellm is the whole
// maintenance story.
// =============================================================================

export interface CatalogProvider {
  /** The LiteLLM provider id, which is what the models route is keyed by. */
  id: string
  display_name: string
  /** An icon slug the frontend resolves to its own asset, or an empty string. */
  icon: string
  /** The suggested provider_kind for models of this provider. Advisory. */
  provider_kind: ProviderKind
  needs_key: boolean
  needs_base_url: boolean
  /** How many of this provider's models are conversational. */
  model_count: number
  /** How many models LiteLLM lists in every mode, including embeddings. */
  total_model_count: number
}

export interface CatalogModel {
  /** The model name as LiteLLM lists it, which is what model_name stores. */
  id: string
  provider: string
  /** `id` with the provider prefix applied, for a `litellm` provider_kind. */
  qualified_id: string
  /** The model_cost key the enrichment came from, or null when unpriced. */
  catalog_key: string | null
  mode: string | null
  max_input_tokens: number | null
  max_output_tokens: number | null
  /** USD per million tokens. null means the catalog has no price, not zero. */
  input_price_per_million: number | null
  output_price_per_million: number | null
  /**
   * Load-bearing rather than decoration: this agent is entirely tool driven,
   * so false means the model cannot drive it and null means nobody knows.
   */
  supports_function_calling: boolean | null
  supports_vision: boolean | null
  supports_reasoning: boolean | null
  /** True when LiteLLM carries cost and capability metadata for this model. */
  in_catalog: boolean
  is_chat: boolean
}

export interface ProviderCatalogResponse {
  /** False when litellm is not importable on the server; `data` is then empty. */
  available: boolean
  data: CatalogProvider[]
}

export interface ModelCatalogResponse {
  available: boolean
  /** null when the requested provider is not one LiteLLM knows about. */
  provider: CatalogProvider | null
  data: CatalogModel[]
}

// =============================================================================
// Model registry
// =============================================================================

/**
 * One configured model, exactly as `GET /agent/api/models` returns it.
 *
 * There is no key on this type because there is none in the response. The row
 * describes its credential with `has_api_key` and `api_key_fingerprint` and
 * nothing else, so a component cannot render a secret it was never given.
 * `api_key` is declared as `never` so an attempt to put a value on a model row
 * fails to compile rather than reaching a render.
 */
export interface AgentModel {
  id: number
  provider_kind: ProviderKind
  /** Passed to LiteLLM. Carries its own provider prefix for `litellm`. */
  model_name: string
  display_name: string
  base_url: string | null
  enabled: boolean
  /** Exactly one row is default, and an untested model cannot be it. */
  is_default: boolean
  supports_reasoning: boolean
  default_reasoning_effort: ReasoningEffort
  supports_vision: boolean
  /** Whether the model reads a PDF, as the model catalogue says. */
  supports_pdf?: boolean
  tools_unreliable: boolean
  /** Naive UTC ISO string, or null when the model has never been tested. */
  last_tested_at: string | null
  /** null before the first test; false after one that failed. */
  last_test_ok: boolean | null
  /** The provider's own message, verbatim, with the key removed. */
  last_test_error: string | null
  has_api_key: boolean
  /** Display safe, never the value: `...abcd sha256:0123456789ab`. */
  api_key_fingerprint: string | null
  /** Which secret answers for this model: `provider:openai` or `model:7`. */
  api_key_source: string | null
  /**
   * Desktop: why this model needs its key again before its next request, or
   * null. The web has no such field: it sends one shared key to every server.
   */
  api_key_request?: string | null
  /** Tokens of a chat the model reads, or null when the catalogue does not know it. */
  context_window?: number | null
  created_at: string
  updated_at: string
  /** Never present. Declared so nothing can assign a key onto a model row. */
  api_key?: never
}

export interface CreateModelPayload {
  provider_kind: ProviderKind
  model_name: string
  /** Defaults to model_name on the server when blank. */
  display_name?: string
  /** Required for `ollama` and `openai_compatible`, refused otherwise. */
  base_url?: string | null
  default_reasoning_effort?: ReasoningEffort
  enabled?: boolean
  supports_reasoning?: boolean
  supports_vision?: boolean
  tools_unreliable?: boolean
  /** Write only. One paste serves every model of a provider at scope. */
  api_key?: string
  /** `provider` by default, which is what makes one key serve many models. */
  api_key_scope?: ApiKeyScope
}

export interface UpdateModelPayload {
  display_name?: string
  base_url?: string | null
  default_reasoning_effort?: ReasoningEffort
  enabled?: boolean
  supports_reasoning?: boolean
  supports_vision?: boolean
  tools_unreliable?: boolean
  /**
   * Write only, and blank means keep the existing key rather than clear it.
   * The input starts empty even when a key is configured, so a save that read
   * blank as "clear it" would unconfigure the provider on every unrelated edit.
   */
  api_key?: string
  api_key_scope?: ApiKeyScope
}

export interface ModelTestResult {
  ok: boolean
  /** On failure this is the provider's own message, which the operator needs. */
  message: string
  latency_ms: number
  /** The refreshed row. Absent when the request never reached the provider. */
  data?: AgentModel
}

// =============================================================================
// Settings
// =============================================================================

/**
 * Every agent setting, as `GET /agent/api/settings` renders it.
 *
 * Money and percentage values travel as decimal strings, not floats, so a limit
 * an operator typed is stored and shown exactly as typed. Parse them only where
 * arithmetic is actually needed.
 */
export interface AgentSettings {
  /** The master switch. Off on a fresh install. */
  trading_enabled: boolean
  require_analyzer_mode: boolean
  /** null when unset. The defaults payload carries an empty string instead. */
  system_prompt: string | null
  default_reasoning_effort: ReasoningEffort
  max_orders_per_session: number
  max_order_quantity: number
  /** Decimal string, for example '500000.00'. */
  max_order_value: string
  /** Decimal string, 0 to 100. */
  max_price_deviation_pct: string
  duplicate_order_window_seconds: number
  allowed_exchanges: string[]
  allowed_products: string[]
  /** Empty means every symbol. The blocklist is the targeted tool. */
  symbol_allowlist: string[]
  symbol_blocklist: string[]
  /** Decimal string, 0 to 100. */
  max_funds_utilization_pct: string
  allow_bulk_destructive: boolean
  kill_switch: boolean
  kill_switch_file: string
  /** The connectors (MCP) switch. On by default: the servers that ship are read-only. */
  mcp_enabled: boolean
  /** Whether a short question with nothing to act on goes to the provider's quick model. */
  quick_model: boolean
  /** US dollars API models may cost in an IST month, as a decimal string; '0' is no limit. */
  monthly_spend_limit_usd: string
  /** Whether a model reads chats for lasting facts to keep in the bot's memory. Off by default. */
  memory_notice: boolean
  /** Whether a chat shows each answer's tokens and cost, and the conversation's total. */
  show_usage: boolean
  /**
   * What Enter does with a message sent while a bot works: `steer` it into the
   * running turn (the default) or `queue` it for after. Ctrl or Cmd with Enter
   * does the other one.
   */
  follow_up_default: 'steer' | 'queue'
  /** Whether a chat shows each tool step and the bot's reasoning, and not only what it does in plain words. */
  show_tool_calls: boolean
  /** The trader's own messages wear the answering bot's colour. On by default. */
  color_user_bubbles: boolean
}

/**
 * A partial settings write.
 *
 * The server parses and validates every field before it writes any of them, so
 * a request carrying one bad value changes nothing at all, and an unknown key
 * is rejected rather than ignored. A decimal field accepts a number as well as
 * a string; send an empty string to clear `system_prompt`.
 */
export type AgentSettingsUpdate = Partial<
  Omit<
    AgentSettings,
    | 'max_order_value'
    | 'max_price_deviation_pct'
    | 'max_funds_utilization_pct'
    | 'monthly_spend_limit_usd'
  >
> & {
  max_order_value?: string | number
  max_price_deviation_pct?: string | number
  max_funds_utilization_pct?: string | number
  monthly_spend_limit_usd?: string | number
}

export interface AgentSettingsResponse {
  data: AgentSettings
  /** What each field reverts to, shipped alongside so the screen needs no copy. */
  defaults: AgentSettings
}

// =============================================================================
// Web search
//
// Separate from AgentSettings on purpose, and separate on the wire too. A key
// must not travel in the same payload as a display setting, so the config PUT
// takes no key at all and each provider's key has its own route: a presence
// boolean and a fingerprint on the way out, a write-only value on the way in.
//
// No web search key ever goes in `.env`, including Perplexity's. They live in
// `ag_secret` under `websearch:{provider}`, encrypted with the same Fernet as
// every other agent credential.
// =============================================================================

/** The providers `ag_setting.websearch_provider` accepts. */
export type WebSearchProviderId =
  | 'duckduckgo'
  | 'exa'
  | 'firecrawl'
  | 'perplexity'
  | 'serpapi'
  | 'tavily'
  | 'tinyfish'

/** The providers that can also read a whole page, for `web_fetch`. */
export type WebFetchProviderId = 'exa' | 'firecrawl' | 'tinyfish'

/**
 * What a provider gives back, and why that decides which tool it answers.
 *
 * A list of links and a synthesised answer are different kinds of result, so
 * they are different tools: presenting one upstream summary as though it were
 * search results would let it enter the model's context wearing the authority
 * of primary sources.
 */
export type WebSearchResultKind = 'links' | 'answer'

/** The web tools a provider answers. Reading a page is `web_fetch`, see `fetch`. */
export type WebSearchTool = 'web_search' | 'web_research'

/**
 * One selectable provider, with its key described and never shown.
 *
 * There is no key on this type because there is none in the response, exactly
 * as with AgentModel. `api_key` is declared as `never` so an attempt to put a
 * value on a provider row fails to compile rather than reaching a render.
 */
export interface WebSearchProvider {
  id: WebSearchProviderId
  label: string
  /** False only for DuckDuckGo, which is why search works with nothing set up. */
  needs_key: boolean
  result_kind: WebSearchResultKind
  /** The tool this provider answers when it is the search provider. */
  tool: WebSearchTool
  /** One sentence an operator can choose on. */
  description: string
  /** True when the same key also answers `web_fetch`, which reads a whole page. */
  fetch: boolean
  /** True when the key answers `web_research`, a written answer with its sources. */
  research: boolean
  has_api_key: boolean
  /** Display safe, never the value: `...abcd sha256:0123456789ab`. */
  api_key_fingerprint: string | null
  /** Naive UTC ISO string, or null when the key has never been handed over. */
  api_key_last_used_at: string | null
  /** True when the provider can run: it needs no key, or one is stored. */
  ready: boolean
  /** Never present. Declared so nothing can assign a key onto a provider row. */
  api_key?: never
}

/**
 * Today's outbound search count against the daily cap.
 *
 * The per-turn budget alone is bypassed by sending another message, which is
 * why the daily one is persisted. It is counted on the IST date and resets
 * itself with no scheduled job.
 */
export interface WebSearchUsage {
  /** The IST date the count belongs to, `YYYY-MM-DD`. */
  date: string
  count: number
  /** `daily_cap - count`, never negative. */
  remaining: number
}

export interface WebSearchConfig {
  /** The provider asked first. One without a key, or without links, hands over to another. */
  provider: WebSearchProviderId
  /** Which provider with a key web_fetch tries first. */
  fetch_provider: WebFetchProviderId
  /** Whether a page none of them reads is read from this computer. */
  fetch_direct: boolean
  /** True when web_fetch can run: with a key of theirs, or from this computer. */
  fetch_ready: boolean
  /**
   * Where company fundamentals are looked for first, best first. A search for
   * fundamentals tries these in order and only then the open web. Empty means
   * the preference is off.
   */
  preferred_sources: string[]
  /** The model web_research runs. */
  perplexity_model: string
  /** How many searches one turn may make. */
  max_calls_per_turn: number
  /** How many searches one day may make, counted in the database. */
  daily_cap: number
  usage: WebSearchUsage
  providers: WebSearchProvider[]
}

/** What each configurable field reverts to. */
export interface WebSearchDefaults {
  provider: WebSearchProviderId
  fetch_provider: WebFetchProviderId
  fetch_direct: boolean
  preferred_sources: string[]
  perplexity_model: string
  max_calls_per_turn: number
  daily_cap: number
}

/**
 * A partial web search configuration write.
 *
 * The server validates every field before it writes any of them, an unknown key
 * is rejected rather than ignored, and an out-of-range cap is refused rather
 * than clamped. Send an empty `perplexity_model` to restore the shipped default.
 */
export type WebSearchConfigUpdate = Partial<WebSearchDefaults>

export interface WebSearchConfigResponse {
  data: WebSearchConfig
  defaults: WebSearchDefaults
}

export interface WebSearchTestResult {
  ok: boolean
  provider: WebSearchProviderId
  /** On failure this is the provider's own reason, which the operator needs. */
  message: string
  latency_ms: number
  /** Links for a search provider, citations for Perplexity. */
  result_count: number
  /** The refreshed config: a passing test updates the key's last use. */
  data: WebSearchConfig
}

// =============================================================================
// Voice
//
// The spoken surface, shaped like web search above and for the same reasons:
// one credential of its own, a handful of tunables, and no key value on the
// wire in either direction. The configuration PUT takes no key at all and the
// key has its own route.
//
// The key is an `ag_secret` under `voice:openai`, deliberately separate from
// any `openai` provider key: an operator may run the intelligence on Claude or
// a local model and still want OpenAI's ears and mouth.
//
// Desktop (D-043): there is no approval word. The web's note here described an
// order phrase that was removed; an order is approved by a plain yes after it
// is read back, decided by the server (`/voice/approve`), or by the card.
// =============================================================================

/**
 * The configurable half of the voice settings, which is also what they revert to.
 *
 * `voice_agent_name` is what a trader calls the agent and carries no authority:
 * an order is approved by confirming it out loud after the agent has read it
 * back, or by tapping the card. Sending an empty string restores the shipped
 * default rather than clearing it, since the name may not be blank.
 */
export interface VoiceDefaults {
  /** The master switch. Off means the mic never renders. */
  voice_enabled: boolean
  /** The speech model. `gpt-live-1` hears and speaks; it decides nothing. */
  voice_model: string
  /** Which OpenAI voice speaks, from the `speakers` list on the config. */
  voice_speaker: string
  /** What the trader calls the agent. Letters and spaces, up to 40. */
  voice_agent_name: string
  /** Whether mutating tools reach the voice surface. Subject to trading_enabled. */
  voice_trading_enabled: boolean
  /** How long a spoken approval stays open, 5 to 300. */
  voice_confirm_window_seconds: number
  /** Hang up after this long with nobody speaking. An open mic is billed. */
  voice_idle_timeout_seconds: number
}

/**
 * The stored OpenAI voice key, described and never shown.
 *
 * `api_key` is declared as `never` for the same reason it is on AgentModel: an
 * attempt to put a key value on this object fails to compile rather than
 * reaching a render.
 */
export interface VoiceKeyRow {
  has_value: boolean
  /** Display safe, never the value: `...abcd sha256:0123456789ab`. */
  fingerprint: string | null
  /** Naive UTC ISO string, or null when the key has never been handed over. */
  last_used_at: string | null
  /** Never present. Declared so nothing can assign a key onto this row. */
  api_key?: never
}

/**
 * The whole voice configuration, as `GET /agent/api/voice` renders it.
 *
 * `trading_enabled_master` is the platform-wide agent trading switch, repeated
 * here so the panel can say what `voice_trading_enabled` will actually do:
 * `trading_effective` is the conjunction, and it is the only one of the three
 * that describes what a spoken order request can reach.
 */
export interface VoiceConfig extends VoiceDefaults {
  /** The agent-wide trading switch. Not editable from the voice routes. */
  trading_enabled_master: boolean
  /** `trading_enabled_master && voice_trading_enabled`. */
  trading_effective: boolean
  /** The selectable voices. Advisory, like the model catalogue. */
  speakers: string[]
  key: VoiceKeyRow
  /** Shipped alongside by the settings module rather than under the envelope. */
  defaults?: VoiceDefaults
  /** Never present. Declared so nothing can assign a key onto the config. */
  api_key?: never
}

/**
 * A partial voice configuration write.
 *
 * Validated as a whole before anything is written, so a request carrying one
 * bad value changes nothing, and an unknown key is rejected rather than ignored.
 */
export type VoiceConfigUpdate = Partial<VoiceDefaults>

export interface VoiceConfigResponse {
  data: VoiceConfig
  /** null only if the server ever stops sending them; the panel then omits its hints. */
  defaults: VoiceDefaults | null
}

export interface VoiceTestResult {
  ok: boolean
  /** On failure this is the vendor's own reason, which the operator needs. */
  message: string
  latency_ms: number
  /** The model the test asked for, which is what a 404 from the vendor is about. */
  model: string
  /** The refreshed config: a passing test updates the key's last use. */
  data: VoiceConfig
}

// =============================================================================
// The ChatGPT plan: Sign in with ChatGPT
//
// Wire contract for the routes under `/agent/api/chatgpt`. The backend matches
// these types. Every route is session authenticated and CSRF checked, answers
// `{status: 'success', data}` on success and `{status: 'error', message}` on
// failure, where `message` is a sentence written for the trader. The client
// also accepts a flat payload, as the routes before this contract sent.
//
// | Call                     | Route                                   | Body                  | Answer                         |
// | ------------------------ | --------------------------------------- | --------------------- | ------------------------------ |
// | getChatGptStatus         | GET    /agent/api/chatgpt/status        |                       | `data`: ChatGptStatus          |
// | startChatGptLogin        | POST   /agent/api/chatgpt/login         | `{}`                  | top level: ChatGptLoginStart   |
// | cancelChatGptLogin       | POST   /agent/api/chatgpt/cancel        | `{}`                  | `data`: ChatGptLogin           |
// | createChatGptImportCode  | POST   /agent/api/chatgpt/import-code   | `{}`                  | `data`: ChatGptImportCode      |
// | disconnectChatGpt        | DELETE /agent/api/chatgpt/session       | `{forget_account}`    | top level: ChatGptDisconnect   |
// | (download link)          | GET    /agent/api/chatgpt/sign-in-tool  |                       | the tool, as a file            |
//
// The login answer also carries `data`, the login snapshot without the
// authorization URL, which is the shape a status poll repeats.
//
// `POST /chatgpt/login` answers 403 with a sentence when the request did not
// come straight from the machine running OpenAlgo (a loopback peer with no
// forwarding header). The panel then offers the transferred sign-in.
//
// Security invariants of this contract:
//
// - No field carries a token, an authorization code, a PKCE verifier or the
//   transferred credential record.
// - `authorization_url` carries the flow's state and nonce, so it travels only
//   in the reply to the start, to the operator who started it. Status never
//   repeats it.
// - The import code travels only in the reply that creates it. The browser
//   keeps it and the authorization URL in memory, never in storage, and never
//   logs either.
//
// Desktop: `import-code` and `sign-in-tool` are the server build's routes
// only; `sign_in_tool` in the status says whether this build has them. A start
// that finds another one still opening answers `reused` with no page address.
// =============================================================================

/** One direct sign-in's states. `pending` is the only live one. */
export type ChatGptLoginState =
  | 'idle'
  | 'pending'
  | 'authorised'
  | 'expired'
  | 'failed'
  | 'cancelled'

/** The direct sign-in the server runs, at most one at a time. */
export interface ChatGptLogin {
  state: ChatGptLoginState
  flow_id: string | null
  /** Unix seconds the sign-in stops waiting for OpenAI's answer. */
  expires_at: number | null
  /** A trader-facing sentence for a terminal state; empty otherwise. */
  message: string
}

/** The reply to the start of a direct sign-in. */
export interface ChatGptLoginStart {
  /** OpenAI's authorize page, opened in a new tab. */
  authorization_url: string
  flow_id: string
  /** Unix seconds the sign-in stops waiting. */
  expires_at: number | null
  /** The sign-in was already waiting, started before this request. */
  reused: boolean
}

/** A single-use code that lets the local sign-in tool upload to this server. */
export interface ChatGptImportCode {
  code: string
  /** Unix seconds the code stops being accepted, ten minutes after it was made. */
  expires_at: number
}

/** What disconnecting did. */
export interface ChatGptDisconnect {
  /** True only when OpenAI confirmed it withdrew the access. */
  revoked: boolean
  /** The server's sentence about what happened. */
  message: string
}

/** Whether a ChatGPT plan is signed in, and what a sign-in is doing. */
export interface ChatGptStatus {
  /** A sign-in with plan usage allowed is stored. */
  authorised: boolean
  /** The ChatGPT account's email, from the verified ID token. */
  email: string | null
  /** Display safe, never the value: `...abcd sha256:0123456789ab`. */
  fingerprint: string
  /** The granted scopes include `chatgpt.tokens.use.direct`. */
  plan_usage_allowed: boolean
  /** The sign-in was made with the local tool and uploaded, so OpenAI cannot yet revoke it. */
  transferred: boolean
  /**
   * A ChatGPT account is saved, with or without a sign-in. Another account is
   * refused until it is removed with `disconnectChatGpt({ forgetAccount: true })`.
   */
  account_saved: boolean
  /** This request may start the direct sign-in: a loopback peer with no forwarding header. */
  direct_sign_in: boolean
  /** Desktop: this build takes a sign-in made on another computer, with the sign-in tool. */
  sign_in_tool: boolean
  /** An earlier sign-in from before Sign in with ChatGPT was removed and no new one is stored. */
  old_sign_in_removed: boolean
  login: ChatGptLogin
  /** Never present. Declared so nothing can assign a token onto this object. */
  api_key?: never
}

// =============================================================================
// Conversations, messages and the shared stream vocabulary
// =============================================================================

export interface Conversation {
  id: number
  user_id: string
  title: string | null
  surface: AgentSurface
  /** Agno's own session id, needed to resume a paused run. */
  agno_session_id: string | null
  created_at: string
  updated_at: string
  /** The bot the chat belongs to; null for the built-in one. */
  bot_id?: number | null
  /** The model this chat was given; null follows the default. */
  model_id?: number | null
  /** Where it was opened when not the Agent page: `trading` for the panel beside the chart. */
  opened_on?: 'trading' | null
  /** True while the server is writing an answer in this chat. */
  running?: boolean
  /** How many messages wait in this chat for its answer to end. */
  queued?: number
}

/**
 * A bot: its own instructions, model and tool scope.
 *
 * A bot only narrows what a chat would get. Null `toolkits` or `connectors`
 * means every one; `may_trade` is ANDed with the chat's trading switch and the
 * operator's, and is the only control of the order tools.
 */
export interface Bot {
  id: number
  name: string
  description: string | null
  instructions: string | null
  color: string | null
  /** The ink of the mascot's face; null cuts the face out of the body. */
  face_color: 'white' | 'black' | null
  /** The mascot's body, one of the server's `BODY_SHAPES`; null is the candle. */
  shape: string | null
  /** Null runs on the default model set in Agent settings. */
  model_id: number | null
  /** Null uses the model row's own. */
  reasoning_effort: ReasoningEffort | null
  toolkits: string[] | null
  connectors: string[] | null
  /** The skills turned on for it. Stored, and read by no screen of the desktop yet. */
  skills: string[] | null
  may_trade: boolean
  /**
   * Its orders and account reads go to the sandbox whatever the platform's
   * mode. Off by default.
   */
  paper: boolean
  /** Out of the sidebar and unable to answer until restored; its chats are kept. */
  archived: boolean
  position: number
  /** Its routines start runs. Stored, and read by no screen of the desktop yet. */
  automations_on: boolean
  created_at: string
  updated_at: string
}

/**
 * The built-in bot every chat without a bot of its own belongs to, and the one
 * the panel on the Charts page runs: every field of a bot under id null. It is never
 * archived or deleted.
 */
export type BuiltinBot = Omit<Bot, 'id'> & { id: null }

/** One of the trader's bots, or the built-in bot. */
export type AnyBot = Bot | BuiltinBot

/** How a route names a bot: its id, or `builtin` for the built-in bot. */
export type BotRef = number | 'builtin'

export const BUILTIN_REF = 'builtin'

export function botRef(bot: Pick<AnyBot, 'id'>): BotRef {
  return bot.id ?? BUILTIN_REF
}

/** Whether a bot is one the trader made, which can be archived and deleted. */
export function isOwnBot(bot: AnyBot): bot is Bot {
  return bot.id !== null
}

/** The fields a bot is created or changed with. */
export type BotValues = Partial<
  Pick<
    Bot,
    | 'name'
    | 'description'
    | 'instructions'
    | 'color'
    | 'face_color'
    | 'shape'
    | 'model_id'
    | 'reasoning_effort'
    | 'toolkits'
    | 'connectors'
    | 'may_trade'
    | 'paper'
    | 'archived'
    | 'position'
  >
>

/** A toolkit a bot can be given. */
export interface BotToolkit {
  key: string
  description: string
}

export interface BotListing {
  bots: Bot[]
  builtin: BuiltinBot
  toolkits: BotToolkit[]
}

/**
 * One image, video or audio clip a connector's answer carried, kept on this
 * OpenAlgo server. `url` is a path on this server, never the media's own host,
 * and reaches a page only through `readMedia` in `lib/agent/media.ts`.
 */
export interface AgentMedia {
  id: string
  kind: 'image' | 'video' | 'audio'
  mime: string
  /** The prompt the call sent, or what made it: the image's alt text. */
  alt: string
  /** `too_large` when it went over the size limit and nothing was kept. */
  state: 'ready' | 'too_large'
  /** `/agent/api/media/<chat>/<id>`, or empty when too large. */
  url: string
  bytes: number
  /** The limit it went over, when too large. */
  limit_bytes?: number
}

/**
 * One tool call, as both the live stream and a stored message describe it.
 *
 * `tool_start` supplies id, name and args; the matching `tool_end` adds ok,
 * result and duration, and a stored message carries the merged entry. The
 * outcome fields are therefore optional: their absence means the call is still
 * open, not that it succeeded.
 */
/**
 * A connector tool's own view (MCP Apps) on the call that showed it. The page
 * and what the call gave it are named by digest; the chat fetches both. It
 * reaches the page only through `readMcpApp` in `lib/agent/mcpApps/app.ts`.
 */
export interface AgentMcpApp {
  /** The connector's key. */
  server: string
  server_title: string
  tool: string
  tool_title: string
  /** The kept page's digest: `/agent/api/apps/<chat>/<page>`. */
  page: string
  /** The digest of the call's input and answer: `/agent/api/apps/<chat>/calls/<call>`. */
  call: string
}

export interface ToolCall {
  id: string
  name: string
  args?: Record<string, unknown>
  /** False when the call raised or returned an error. */
  ok?: boolean
  /** JSON safe and length capped by the server. */
  result?: unknown
  /**
   * The call was made before the model had the tool's schema, so nothing ran
   * and the result is that schema. `ok` is false, but it is not a failure.
   */
  loaded?: boolean
  /**
   * The call changes something the trader owns (an order, a save), as the
   * server classes it: one that did not go through always shows.
   */
  writes?: boolean
  /**
   * The call did not do what it was asked, as the server read it: it raised, or
   * the platform, the broker or a connector refused it.
   */
  failed?: boolean
  /** Why a failed call did not go through, in its result's own words, when it gives them. */
  reason?: string
  /** Desktop: the call was sent and no clear answer came back, so it may have been done. */
  unclear?: boolean
  /** Wall clock seconds, or null when the call was not measured. */
  duration?: number | null
  /** The images, videos and sound the call's answer carried, when it was a connector's. */
  media?: AgentMedia[]
  /** The connector's own view of the call's answer, shown in place of the step. */
  app?: AgentMcpApp
  /**
   * How much of the answer's text came before the call, in UTF-16 code units:
   * where the answer splits into the messages either side of the step.
   */
  at?: number
}

/**
 * Which of two places a turn was billed to.
 *
 * `metered` is a per-token price against a provider key. `subscription` is a
 * ChatGPT Plus or Pro plan, which has no per-token price at all: the turn is
 * covered by a monthly fee that was paid whether or not it happened.
 *
 * The distinction is not cosmetic. Eight of the ten `chatgpt/` models share a
 * bare name with an `openai/` model, so two rows in the registry can both read
 * GPT-5.4 and bill to different places. This field is what tells them apart
 * after the fact, on the turn itself.
 */
export type UsageBilling = 'subscription' | 'metered'

/**
 * What a turn consumed, in tokens and money.
 *
 * Every usage frame carries the running total for the turn, not a delta, so a
 * client renders the latest and discards the one before it.
 *
 * `cost_usd` is null when the model is absent from LiteLLM's price table.
 * **Render that as unknown, never as zero.** Showing tokens and admitting the
 * price is not known beats inventing a number.
 *
 * A subscription turn is the one case where null does not mean unknown: there
 * is no per-token price to know, so `billing` is what separates "nobody
 * published a price" from "this turn came out of a plan you already pay for".
 * Both still refuse to render $0.00, which would say the turn was free.
 */
export interface Usage {
  /** Prompt tokens billed, including cached ones. */
  input_tokens: number
  output_tokens: number
  total_tokens: number
  cached_tokens: number
  reasoning_tokens: number
  /** Computed locally from LiteLLM's price table. null means unknown. */
  cost_usd: number | null
  /** The model id the provider billed, as the provider reported it. */
  model: string | null
  /** Milliseconds from the start of the run to its first token. */
  ttft_ms: number | null
  /**
   * Which billing path the turn took. Optional because a message stored before
   * this field existed has none, and an older row must still render.
   */
  billing?: UsageBilling
  /**
   * Tokens the turn's last model call read and wrote: how much of the model's
   * context the conversation fills. Absent on a row stored before it existed,
   * and null when no call reported any.
   */
  context_tokens?: number | null
  /** The model's input window, or null when the catalog does not know it. */
  context_window?: number | null
}

/**
 * Why the model reads no further up: a summary OpenAlgo wrote after a turn
 * (`auto`) or on Compact context (`manual`). `fresh` is a fresh start: no
 * summary, and the model reads nothing above it.
 */
export type CompactionBy = 'auto' | 'manual' | 'fresh'

/** One pending decision on a paused run. */
export interface ConfirmRequirement {
  /** Agno's requirement id. Empty when only the flat tool list was available. */
  id: string
  tool_call_id: string
  tool_name: string
  /** Model supplied and already redacted by the server; a save's text is whole instead. */
  args: Record<string, unknown>
  /**
   * Required arguments the call does not carry, named by the server from the
   * tool's own signature, and what a save's card could not show. Absent on a requirement stored before it existed.
   * A tool that takes no arguments has none missing, so it stays approvable.
   */
  missing?: string[]
  kind: RequirementKind
  /** Desktop: why the trader is asked, where the call would run without a card elsewhere. */
  reason?: string
}

/**
 * Where an item came from: what OpenAlgo started the answer for, `chat` for a
 * chat the trader asked in, or `channel` for an alert channel.
 */
export type InboxOrigin = MessageOrigin | 'chat' | 'channel'

/**
 * What waits on the trader: `approval` (a call), `question` (a bot's
 * question), `sign_in` (a connector a run waits on), `failed` (an answer
 * OpenAlgo could not start, one per failure streak) or `channel` (an alert
 * channel that stopped: WhatsApp logged OpenAlgo out). The web's `engine` and
 * `offer` are not here: the desktop has neither.
 */
export type InboxKind = 'approval' | 'question' | 'sign_in' | 'failed' | 'channel'

/** The alert channel a `channel` item says stopped. */
export type StoppedChannel = 'whatsapp'

/** One call of a run's approval, as its `confirm` card showed it. */
export interface InboxRequirement {
  id: string
  tool_call_id: string
  tool_name: string
  args: Record<string, unknown>
  /** Arguments the call lacks: it cannot be approved, only rejected. */
  missing: string[]
  kind: 'order' | 'connector' | 'confirmation'
  /** What approving it does, in one sentence. */
  summary: string
  /** Desktop: why the trader is asked, where the call would run without a card elsewhere. */
  reason?: string
}

/** What an item shows and what answering it sends; its fields depend on its kind. */
export interface InboxCard {
  /** An approval's run: an API model's paused run. */
  source?: 'api'
  requirements?: InboxRequirement[]
  /**
   * Whether the turn that asked could place orders: a paused run's resumed run
   * keeps it, and a question's answer runs with it.
   */
  trading?: boolean
  /** An order of it goes to the sandbox. */
  paper?: boolean
  /** A question's questions, in the `ask_trader` card's shape. */
  questions?: unknown[]
  /** A report's text, for a question its run asked. */
  report?: string
  /** The page that fixes a failure, a sign-in or a stopped channel. */
  fix?: string
  /** The alert channel that stopped, on a `channel` item. */
  channel?: StoppedChannel
}

/** One thing that waits on the trader. Every surface reads the same item. */
export interface InboxItem {
  id: number
  bot_id: number | null
  /** The chat it is answered in; null where it has none. */
  conversation_id: number | null
  kind: InboxKind
  origin: InboxOrigin
  subject: string
  text: string
  /** An OpenAlgo page it points to, such as a connector's. */
  link?: string | null
  card: InboxCard
  run_id: string | null
  request_id: string | null
  routine_id: number | null
  state: 'open' | 'settled'
  /** UTC ISO of an approval's deadline. */
  expires_at: string | null
  settled_at: string | null
  outcome: string | null
  created_at: string
  /** Where its conversation was asked: the Agent chat, or the Charts page's panel (`chart`). */
  surface?: AgentSurface | null
}

export interface InboxView {
  /** The open items, newest first. */
  rows: InboxItem[]
  /** How many items are open: what waits on the trader now. */
  count: number
}

/** An approval's decision, or a question's answer as the question card writes it. */
export type InboxAnswer =
  | { decision: 'approve' | 'reject'; note?: string }
  | { text: string; trading_enabled?: boolean }

export async function getInbox(): Promise<InboxView> {
  const response = await webClient.get<{ data: InboxView }>(`${AGENT_API_BASE}/inbox`)
  return response.data.data
}

/** Answer an item in place, through the same checks the chat uses. */
export async function answerInboxItem(id: number, answer: InboxAnswer): Promise<void> {
  await webClient.post(`${AGENT_API_BASE}/inbox/${id}/answer`, answer)
}

/** Dismiss an item that asks no decision on a call. */
export async function dismissInboxItem(id: number): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/inbox/${id}`)
}

/** A chat app the trader talks to their bots from, once paired. */
export interface ChatChannel {
  kind: 'telegram' | 'whatsapp' | ChatAppKind
  /** How the app names the account, such as `@trader` or `+919876543210`. */
  label: string
  bot_id: number | null
  conversation_id: number | null
  /** Whether turns started from the app may use the order tools. Off until turned on. */
  trading: boolean
  /** Off keeps the pairing, and each message gets one line saying the bot is paused there. */
  enabled: boolean
  created_at: string
}

/** The chat apps connected with the trader's own app tokens, from Agent settings. */
export type ChatAppKind = 'slack' | 'discord'

/** How a Slack or Discord connection stands. It never carries a token. */
export interface ChatAppStatus {
  /**
   * `set` when every token is sealed and opens here, `unreadable` when one does not open,
   * `partial` when only some of the connection is saved.
   */
  tokens: 'set' | 'missing' | 'unreadable' | 'partial'
  /** The bot's name there, once connected. */
  bot_name: string | null
  /** The Slack workspace's name; null for Discord. */
  workspace: string | null
  /** The Discord channel the trader is also answered in; null for none. */
  channel_id: string | null
  running: boolean
  connected: boolean
  /** Why it is not connected, in the trader's words. */
  problem: string | null
}

export interface ChannelListing {
  channels: ChatChannel[]
  /** Whether OpenAlgo's Telegram bot is running, so a code can be sent to it. */
  telegram: { running: boolean; bot_username: string | null }
  /**
   * Whether WhatsApp is linked to OpenAlgo, whether by this trader (only they
   * can turn it on), and whether its bot is connected to receive messages.
   */
  whatsapp: { linked: boolean; yours: boolean; running: boolean }
  slack: ChatAppStatus
  discord: ChatAppStatus
}

/** The tokens each app connects with: Slack's app-level and bot tokens, Discord's bot token. */
export type ChatAppTokens =
  | { kind: 'slack'; app_token: string; bot_token: string }
  | { kind: 'discord'; bot_token: string }

/** A one-time code that pairs the trader's account in a chat app. */
export interface PairingCode {
  code: string
  expires_at: string
  bot_username: string | null
}

export async function listChannels(): Promise<ChannelListing> {
  const response = await webClient.get<{ data: ChannelListing }>(`${AGENT_API_BASE}/channels`)
  return response.data.data
}

export async function makePairingCode(kind: ChatChannel['kind']): Promise<PairingCode> {
  const response = await webClient.post<{ data: PairingCode }>(
    `${AGENT_API_BASE}/channels/${kind}/code`
  )
  return response.data.data
}

/** Turn on a chat app that needs no code: WhatsApp, linked to OpenAlgo by this trader. */
export async function turnOnChannel(kind: 'whatsapp'): Promise<ChatChannel> {
  const response = await webClient.post<{ data: ChatChannel }>(`${AGENT_API_BASE}/channels/${kind}`)
  return response.data.data
}

export async function setChannelTrading(
  kind: ChatChannel['kind'],
  trading: boolean
): Promise<void> {
  await webClient.patch(`${AGENT_API_BASE}/channels/${kind}`, { trading })
}

/** Let the app's pairing answer, or pause it there without unpairing. */
export async function setChannelEnabled(
  kind: ChatChannel['kind'],
  enabled: boolean
): Promise<void> {
  await webClient.patch(`${AGENT_API_BASE}/channels/${kind}`, { enabled })
}

export async function unpairChannel(kind: ChatChannel['kind']): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/channels/${kind}`)
}

/** Check the tokens with Slack or Discord, seal them and connect. */
export async function connectChatApp(given: ChatAppTokens): Promise<ChatAppStatus> {
  const { kind, ...tokens } = given
  const response = await webClient.put<{ data: ChatAppStatus }>(
    `${AGENT_API_BASE}/chat-apps/${kind}`,
    { tokens }
  )
  return response.data.data
}

/** Pick the one Discord channel the trader is also answered in; null for none. */
export async function pickDiscordChannel(channelId: string | null): Promise<ChatAppStatus> {
  const response = await webClient.patch<{ data: ChatAppStatus }>(
    `${AGENT_API_BASE}/chat-apps/discord`,
    { channel_id: channelId }
  )
  return response.data.data
}

/** Close the connection, remove its tokens and end the trader's pairing there. */
export async function disconnectChatApp(kind: ChatAppKind): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/chat-apps/${kind}`)
}

/** Approve or reject one pending call, in the list form `/chat/confirm` takes. */
export interface ConfirmDecision {
  /** The requirement id, or the tool call id when there is no requirement id. */
  id: string
  approved: boolean
  /** The tool name, recorded on the audit row. */
  tool?: string
}

/**
 * Everything a stored turn carries beside its prose, in the order it happened.
 *
 * The server folds the turn's non-token frames into `ag_message.notices`, each
 * keeping its own `type` discriminator, so a reloaded conversation re-renders
 * from the same union the live stream produced. `ui` is the one that differs:
 * the stream sends deltas and the stored entry carries the accumulated string.
 *
 * A `viz` entry is the live frame's dict verbatim, capped at `MAX_STORED_VIZ`
 * per turn by `_TurnRecorder`, so one renderer branch serves a chart that is
 * streaming and the same chart after a reload. An entry with a `type` this
 * client does not know is ignored rather than rendered as text, which is what
 * lets the backend record something new without breaking an older client.
 */
/**
 * One file a stored turn carried, as `stored_metadata` wrote it.
 *
 * No bytes: an attachment is described on the row and never kept there. `kind`
 * is `image` or `text` as the server sniffed it, and is read defensively
 * because the row is free-form JSON written by whatever vocabulary was live.
 */
export interface StoredAttachment {
  name: string
  kind: string
  mime: string
  size: number
  /** Short content hash, so the same file twice is recognisable as the same. */
  digest: string
}

export type MessageNotice =
  | { type: 'notice'; level: NoticeLevel; message: string }
  | { type: 'attachments'; items: StoredAttachment[] }
  | { type: 'error'; message: string; kind: ErrorKind }
  | {
      type: 'confirm'
      run_id: string
      session_id: string
      requirements: ConfirmRequirement[]
      paper?: boolean
      level?: string
    }
  | {
      type: 'ui'
      content: string
      view?: string
      state?: Record<string, unknown>
      /** The cited page addresses the server accepted for the view's `WebSources`. */
      pages?: string[]
    }
  | { type: 'viz'; kind: string; spec: Record<string, unknown>; title: string; source: string }
  | { type: 'question'; id: string; questions: unknown[] }
  /** An automation's report; `question` and `item` are set when its run asked something. */
  | {
      type: 'report'
      routine_id: number
      routine: string
      run_id: number
      run_chat: number | null
      at: string
      question?: string
      item?: string
    }
  | { type: 'quick_model'; model: string }
  | ({ type: 'usage' } & Usage)
  | {
      type: 'compaction'
      by: CompactionBy
      /** The first message the summary kept word for word; absent on a fresh start. */
      first_kept_message_id?: number
      /** How many messages the summary stands for. */
      folded_messages?: number
    }

export interface ChatMessage {
  id: number
  conversation_id: number
  role: MessageRole
  content: string
  tools: ToolCall[]
  notices: MessageNotice[]
  created_at: string
  /** Set on a `user` row OpenAlgo wrote, such as a check-back's opening; null for the trader's words. */
  origin?: MessageOrigin | null
  /** A question the running answer took in while it worked. */
  sent_mid_turn?: boolean
}

/** Who wrote a user row the trader did not type: a check-back's or a watch's opening. */
export type MessageOrigin = 'check_back' | 'routine' | 'watch'

/**
 * A message sent while its chat was answering. The server sends the oldest
 * ones as the chat's next turn when the answer ends, whether or not a page is
 * open, on the model the chat has then.
 */
export interface QueuedMessage {
  id: number
  conversation_id: number
  content: string
  created_at: string
  /** Steered into the running turn, and not taken in yet. */
  steering?: boolean
  /** Why it waits though it was sent to steer; see `FollowUpHeld`. */
  held?: FollowUpHeld | null
  /** The files it carries, by name. */
  files?: { name: string; kind: string }[]
  /** Desktop: why its turn could not start. It is not tried again by itself. */
  reason?: string | null
  /**
   * Desktop: nothing but the trader sends it. A message starts by itself only
   * for the sign-in it was sent in, never after a sign-out or a restart.
   */
  waits_for_you?: boolean
}

/**
 * Why a message sent to steer waits instead: `files` (the turn cannot take
 * its files), `person` (the chat waits on the trader's own answer), `restart`
 * (the trader stopped the turn to send it) or, on the desktop, `switches` (it
 * was sent with Trading or Web search set otherwise than the turn's).
 */
export type FollowUpHeld = 'files' | 'page' | 'person' | 'restart' | 'switches'

/** What a waiting question carries: its text and the turn's switches. */
export interface QueueMessagePayload {
  message: string
  /** Only false is sent; absent means on. */
  web_search?: false
  trading_enabled?: boolean
  reasoning_effort?: ReasoningEffort | null
  /** Where it is answered: the trading panel's chats say `chart`; absent means the Agent chat. */
  surface?: 'chat' | 'chart'
  /** The chart the trading panel's message was sent beside, which the bot reads with it. */
  chart_context?: Record<string, unknown>
}

export interface ConversationDetail {
  conversation: Conversation
  messages: ChatMessage[]
  /** What waits on the trader in this chat: a stored card offers its answer only while open. */
  openRequests: InboxItem[]
}

/** A route that reports what it did rather than returning a row. */
export interface AgentAck {
  status: string
  message: string
}

export interface CancelRunResult {
  status: string
  message: string
  run_id: string
}

// =============================================================================
// API Functions
// =============================================================================

const AGENT_API_BASE = '/agent/api'

/**
 * The setup gate: whether /agent has a usable model yet.
 *
 * Cheap enough to poll on mount. The flags travel flat on the envelope rather
 * than under `data`.
 */
export async function getStatus(): Promise<AgentStatus> {
  const response = await webClient.get<AgentStatus>(`${AGENT_API_BASE}/status`)
  return response.data
}

/**
 * Every chat-capable provider LiteLLM knows about, for the setup grid.
 */
export async function listProviders(): Promise<ProviderCatalogResponse> {
  const response = await webClient.get<ProviderCatalogResponse>(
    `${AGENT_API_BASE}/catalog/providers`
  )
  return {
    available: Boolean(response.data?.available),
    data: response.data?.data ?? [],
  }
}

/**
 * One provider's models, enriched with context window, price and tool support.
 *
 * @param provider - The LiteLLM provider id, from listProviders.
 * @param chatOnly - Hide embedding, image and audio models. True by default.
 */
export async function listCatalogModels(
  provider: string,
  chatOnly = true
): Promise<ModelCatalogResponse> {
  const response = await webClient.get<ModelCatalogResponse>(`${AGENT_API_BASE}/catalog/models`, {
    params: { provider, chat_only: chatOnly ? 'true' : 'false' },
  })
  return {
    available: Boolean(response.data?.available),
    provider: response.data?.provider ?? null,
    data: response.data?.data ?? [],
  }
}

/**
 * Every configured model, with its key described and never shown.
 */
export async function listModels(): Promise<AgentModel[]> {
  const response = await webClient.get<{ data: AgentModel[] }>(`${AGENT_API_BASE}/models`)
  return response.data.data ?? []
}

/** One model an AI offers, with the row that already stores it, if any. */
export interface CatalogAiModel {
  /** The stored model name a pick of it keeps. */
  name: string
  label: string
  /** Whether it takes a reasoning effort. */
  reasoning: boolean
  row_id: number | null
}

/** Where an AI sits in the menu: a sign-in, an API key, or this computer. */
export type CatalogSection = 'cloud' | 'api' | 'local'

/** One connected provider, and every model it offers. */
export interface CatalogAi {
  /** `plan`, `api:<kind>`, `litellm:<prefix>` or `local:<kind>`. */
  key: string
  title: string
  section: CatalogSection
  /** Whether a pick of a model with no row adds one; false lists only its rows. */
  addable: boolean
  /** The model the AI runs when none is chosen, by name. */
  default: string | null
  models: CatalogAiModel[]
}

/** Every AI the trader can pick from, in menu order: sign-ins, API keys, this computer. */
export async function listModelCatalog(): Promise<CatalogAi[]> {
  const response = await webClient.get<{ data: CatalogAi[] }>(`${AGENT_API_BASE}/model-catalog`)
  return response.data.data ?? []
}

/** The model row for a model an AI lists, added on the server when it has none yet. */
export async function pickCatalogModel(ai: string, model: string): Promise<AgentModel> {
  const response = await webClient.post<{ data: AgentModel }>(
    `${AGENT_API_BASE}/model-catalog/pick`,
    { ai, model }
  )
  return response.data.data
}

/**
 * Register a model, optionally storing the key it will use.
 *
 * A new model is never the default: the server promotes it on its first passing
 * test, or the operator sets it explicitly. Adding several models of one
 * provider means one create per model, sequentially, reusing the same key.
 *
 * Desktop: the row and its key are saved together, so a key that cannot be
 * stored registers no model (the web keeps the row and answers a 500 with it).
 */
export async function createModel(payload: CreateModelPayload): Promise<AgentModel> {
  const response = await webClient.post<{ data: AgentModel }>(`${AGENT_API_BASE}/models`, payload)
  return response.data.data
}

/**
 * Update a registered model, and replace its key only when one is supplied.
 */
export async function updateModel(id: number, payload: UpdateModelPayload): Promise<AgentModel> {
  const response = await webClient.patch<{ data: AgentModel }>(
    `${AGENT_API_BASE}/models/${id}`,
    payload
  )
  return response.data.data
}

/**
 * Remove a model, its per-model key override and its default status.
 *
 * The server hands the default to another tested, enabled model when the
 * deleted one held it.
 */
export async function deleteModel(id: number): Promise<AgentAck> {
  const response = await webClient.delete<AgentAck>(`${AGENT_API_BASE}/models/${id}`)
  return response.data
}

/**
 * Validate a model's credentials with the cheapest possible real call.
 *
 * A failed test is a 200 carrying `ok: false` and the provider's own message,
 * not an HTTP error: "invalid API key" and "model not found" need different
 * fixes and the operator asked a question that deserves the real answer.
 */
export async function testModel(id: number): Promise<ModelTestResult> {
  const response = await webClient.post<ModelTestResult>(`${AGENT_API_BASE}/models/${id}/test`)
  return response.data
}

/**
 * Make one model the default. Refused with 409 for an untested model.
 */
export async function setDefaultModel(id: number): Promise<AgentModel> {
  const response = await webClient.post<{ data: AgentModel }>(
    `${AGENT_API_BASE}/models/${id}/default`
  )
  return response.data.data
}

/**
 * Every agent setting, with the shipped defaults alongside.
 */
export async function getSettings(): Promise<AgentSettingsResponse> {
  const response = await webClient.get<AgentSettingsResponse>(`${AGENT_API_BASE}/settings`)
  return { data: response.data.data, defaults: response.data.defaults }
}

/** This IST calendar month of the usage ledger, from `GET /agent/api/usage`. */
export interface AgentUsageMonth {
  /** `YYYY-MM`. */
  month: string
  /** What API models billed per token cost this month, in US dollars. */
  spent_usd: number
  /** Metered answers on a model with no published price, missing from `spent_usd`. */
  unpriced: number
}

/** What the agent has spent this month, for the monthly limit's meter. */
export async function getUsage(): Promise<AgentUsageMonth> {
  const response = await webClient.get<{ data: AgentUsageMonth }>(`${AGENT_API_BASE}/usage`)
  return response.data.data
}

/**
 * Persist a partial settings update and return the full settings after it.
 */
export async function updateSettings(values: AgentSettingsUpdate): Promise<AgentSettings> {
  const response = await webClient.put<{ data: AgentSettings }>(
    `${AGENT_API_BASE}/settings`,
    values
  )
  return response.data.data
}

/**
 * The web search configuration, with every key described and none shown.
 *
 * Carries the selected provider, the tunables, today's usage against the daily
 * cap, and one entry per selectable provider. The shipped defaults travel
 * alongside, as they do on getSettings.
 */
export async function getWebSearchConfig(): Promise<WebSearchConfigResponse> {
  const response = await webClient.get<WebSearchConfigResponse>(`${AGENT_API_BASE}/websearch`)
  return { data: response.data.data, defaults: response.data.defaults }
}

/**
 * Select the provider, and set the tunables around it.
 *
 * This never carries a key: keys have their own functions below. An unknown
 * provider is refused with 400 rather than written, because a stored value the
 * tool module does not recognise would leave it quietly falling back to
 * DuckDuckGo while the screen claimed otherwise.
 */
export async function updateWebSearchConfig(
  values: WebSearchConfigUpdate
): Promise<WebSearchConfig> {
  const response = await webClient.put<{ data: WebSearchConfig }>(
    `${AGENT_API_BASE}/websearch`,
    values
  )
  return response.data.data
}

/**
 * Store one provider's key.
 *
 * Refused with 400 for DuckDuckGo, which takes no key, and for a blank value:
 * this route takes only a key, and clearing one is clearWebSearchKey, which
 * says so. The server compares the decrypted plaintext before it writes, so
 * re-saving an unchanged key touches no row.
 *
 * @param provider - `tavily` or `perplexity`.
 * @param apiKey - The plaintext key. Write only, and never returned.
 */
export async function setWebSearchKey(
  provider: WebSearchProviderId,
  apiKey: string
): Promise<WebSearchConfig> {
  const response = await webClient.put<{ data: WebSearchConfig }>(
    `${AGENT_API_BASE}/websearch/providers/${encodeURIComponent(provider)}/key`,
    { api_key: apiKey }
  )
  return response.data.data
}

/**
 * Remove one provider's key.
 *
 * Idempotent: clearing a key that is not there succeeds. A paid provider left
 * selected with no key degrades to DuckDuckGo and says so in the tool result.
 */
export async function clearWebSearchKey(provider: WebSearchProviderId): Promise<WebSearchConfig> {
  const response = await webClient.delete<{ data: WebSearchConfig }>(
    `${AGENT_API_BASE}/websearch/providers/${encodeURIComponent(provider)}/key`
  )
  return response.data.data
}

/**
 * Validate one provider with a single real query.
 *
 * The same shape as testModel, and the same rule: a failed test is a 200
 * carrying `ok: false` and the provider's own message, not an HTTP error. The
 * query runs through the very functions the tools dispatch to, so Perplexity is
 * exercised on the research path rather than the link path.
 *
 * @param provider - The provider to test. DuckDuckGo needs no key.
 * @param apiKey - A key to test in place of the stored one, so a key the
 *   operator has just typed can be checked before it is saved. Never stored by
 *   this call.
 */
export async function testWebSearchProvider(
  provider: WebSearchProviderId,
  apiKey?: string
): Promise<WebSearchTestResult> {
  const response = await webClient.post<WebSearchTestResult>(
    `${AGENT_API_BASE}/websearch/providers/${encodeURIComponent(provider)}/test`,
    apiKey ? { api_key: apiKey } : {}
  )
  return response.data
}

// -----------------------------------------------------------------------------
// Voice
// -----------------------------------------------------------------------------

const VOICE_BASE = `${AGENT_API_BASE}/voice`

/**
 * Read a voice payload that may travel flat or under `data`.
 *
 * The same defence chatGptPayload takes, for the same reason: the agent routes
 * are not uniform about the envelope, and these ones are being written
 * alongside this file. Unwrapping whichever arrived beats a hardcoded guess
 * that turns into a blank panel if it is wrong.
 *
 * @param body - The parsed response body.
 * @param probe - A field the payload itself is known to carry.
 * @returns The payload.
 */
function voicePayload<T>(body: unknown, probe: keyof T & string): T {
  const envelope = body as { data?: unknown } | null | undefined
  const nested = envelope?.data
  if (nested && typeof nested === 'object' && probe in (nested as object)) return nested as T
  return body as T
}

/** The config, plus the defaults from wherever the server chose to hang them. */
function voiceResponse(body: unknown): VoiceConfigResponse {
  const data = voicePayload<VoiceConfig>(body, 'voice_enabled')
  const envelope = body as { defaults?: VoiceDefaults } | null | undefined
  return { data, defaults: data.defaults ?? envelope?.defaults ?? null }
}

/**
 * The voice configuration, with the key described and never shown.
 *
 * Carries the tunables, the selectable voices, whether a key is stored, and
 * both halves of the trading question: the agent-wide switch and what voice
 * can actually reach once that switch is taken into account.
 */
export async function getVoiceConfig(): Promise<VoiceConfigResponse> {
  const response = await webClient.get(VOICE_BASE)
  return voiceResponse(response.data)
}

/**
 * Persist a partial voice configuration update.
 *
 * This never carries a key; the key has its own routes below. Every value is
 * checked before anything is written, so one bad value changes nothing.
 */
export async function updateVoiceConfig(values: VoiceConfigUpdate): Promise<VoiceConfig> {
  const response = await webClient.put(VOICE_BASE, values)
  return voicePayload<VoiceConfig>(response.data, 'voice_enabled')
}

/**
 * Store the OpenAI key the voice session is minted with.
 *
 * Write only, and never returned by any route. A blank value is refused rather
 * than read as a clear, because clearing one is clearVoiceKey, which says so.
 *
 * @param apiKey - The plaintext key.
 */
export async function setVoiceKey(apiKey: string): Promise<VoiceConfig> {
  const response = await webClient.put(`${VOICE_BASE}/key`, { api_key: apiKey })
  return voicePayload<VoiceConfig>(response.data, 'voice_enabled')
}

/**
 * Remove the stored OpenAI voice key.
 *
 * Idempotent. The voice surface stops working until a key is stored again; the
 * settings themselves are left alone, because they are operator intent and this
 * call only revokes the credential behind them.
 */
export async function clearVoiceKey(): Promise<VoiceConfig> {
  const response = await webClient.delete(`${VOICE_BASE}/key`)
  return voicePayload<VoiceConfig>(response.data, 'voice_enabled')
}

/**
 * Prove the stored key works by minting a throwaway session and discarding it.
 *
 * The same rule as testModel and testWebSearchProvider: a failed test is a 200
 * carrying `ok: false` and the vendor's own message, not an HTTP error. "No key
 * stored", "invalid key" and "that model is not available to this account" need
 * different fixes, and the operator asked a question that deserves the real
 * answer. No audio is involved and nothing is left behind.
 *
 * The result travels flat and carries the refreshed configuration under `data`,
 * which is why the probe here is `ok` rather than a configuration field.
 */
export async function testVoice(): Promise<VoiceTestResult> {
  const response = await webClient.post(`${VOICE_BASE}/test`, {})
  return voicePayload<VoiceTestResult>(response.data, 'ok')
}

// -----------------------------------------------------------------------------
// The ChatGPT plan
// -----------------------------------------------------------------------------

const CHATGPT_BASE = `${AGENT_API_BASE}/chatgpt`

/** The local sign-in tool, served by the server build for a remote or Docker install. */
export const CHATGPT_SIGN_IN_TOOL_URL = `${CHATGPT_BASE}/sign-in-tool`

/** The file name the tool downloads as, and the name the shown command runs. */
export const CHATGPT_SIGN_IN_TOOL_FILE = 'chatgpt_sign_in.py'

function chatGptPayload(body: unknown): Record<string, unknown> {
  const envelope = (body ?? {}) as { data?: unknown }
  const nested = envelope.data
  if (nested && typeof nested === 'object' && !Array.isArray(nested)) {
    return nested as Record<string, unknown>
  }
  return envelope as Record<string, unknown>
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function unixSeconds(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

const LOGIN_STATES: readonly ChatGptLoginState[] = [
  'idle',
  'pending',
  'authorised',
  'expired',
  'failed',
  'cancelled',
]

function readLogin(value: unknown): ChatGptLogin {
  const raw = (value ?? {}) as Record<string, unknown>
  const state = LOGIN_STATES.find((known) => known === raw.state) ?? 'idle'
  return {
    state,
    flow_id: text(raw.flow_id) || null,
    expires_at: unixSeconds(raw.expires_at),
    message: text(raw.message),
  }
}

/**
 * The status, copied field by field, so a field the contract does not name
 * never reaches the cache or the screen.
 */
export async function getChatGptStatus(): Promise<ChatGptStatus> {
  const response = await webClient.get(`${CHATGPT_BASE}/status`)
  const raw = chatGptPayload(response.data)
  const authorised = raw.authorised === true
  return {
    authorised,
    email: text(raw.email) || null,
    fingerprint: text(raw.fingerprint),
    plan_usage_allowed:
      typeof raw.plan_usage_allowed === 'boolean' ? raw.plan_usage_allowed : authorised,
    transferred: raw.transferred === true,
    account_saved: raw.account_saved === true,
    direct_sign_in: raw.direct_sign_in === true,
    sign_in_tool: raw.sign_in_tool === true,
    old_sign_in_removed: raw.old_sign_in_removed === true,
    login: readLogin(raw.login),
  }
}

/**
 * The route answers the three fields at the top level, beside a `data` login
 * snapshot that deliberately leaves the authorization URL out.
 */
export async function startChatGptLogin(): Promise<ChatGptLoginStart> {
  const response = await webClient.post(`${CHATGPT_BASE}/login`, {})
  const top = (response.data ?? {}) as Record<string, unknown>
  const nested = chatGptPayload(response.data)
  return {
    authorization_url: text(top.authorization_url) || text(nested.authorization_url),
    flow_id: text(top.flow_id) || text(nested.flow_id),
    expires_at: unixSeconds(top.expires_at) ?? unixSeconds(nested.expires_at),
    reused: (top.reused ?? nested.reused) === true,
  }
}

export async function cancelChatGptLogin(): Promise<ChatGptLogin> {
  const response = await webClient.post(`${CHATGPT_BASE}/cancel`, {})
  return readLogin(chatGptPayload(response.data))
}

export async function createChatGptImportCode(): Promise<ChatGptImportCode> {
  const response = await webClient.post(`${CHATGPT_BASE}/import-code`, {})
  const raw = chatGptPayload(response.data)
  const code = text(raw.code).trim()
  const expiresAt = unixSeconds(raw.expires_at)
  if (!code || expiresAt === null) {
    throw new Error('OpenAlgo did not return an import code. Try again.')
  }
  return { code, expires_at: expiresAt }
}

export interface DisconnectChatGptOptions {
  /** Also remove the saved account and its registration, so another account can sign in. */
  forgetAccount?: boolean
}

/** Unconfirmed reads as not revoked, so the trader is told to remove the access themselves. */
export async function disconnectChatGpt(
  options: DisconnectChatGptOptions = {}
): Promise<ChatGptDisconnect> {
  const response = await webClient.delete(`${CHATGPT_BASE}/session`, {
    data: { forget_account: options.forgetAccount === true },
  })
  const raw = chatGptPayload(response.data)
  return { revoked: raw.revoked === true, message: text(raw.message).trim() }
}

/** The server refused to start the direct sign-in because this browser is not on its machine. */
export function isDirectSignInRefused(error: unknown): boolean {
  return (error as { response?: { status?: unknown } } | null)?.response?.status === 403
}

export interface ListConversationsParams {
  /** One surface, or several for a page that serves more than one. */
  surface?: AgentSurface | readonly AgentSurface[]
  /** Only this bot's chats; left out, every bot's. */
  bot_id?: BotRef
  /** Only the chats opened there: `trading` lists the panel's. */
  opened_on?: 'trading'
  /** Clamped server side to between 1 and 200. Defaults to 100. */
  limit?: number
}

/**
 * The signed-in user's conversations, most recently updated first.
 */
export async function listConversations(
  params: ListConversationsParams = {}
): Promise<Conversation[]> {
  // Several surfaces travel as one comma-separated value, which is what the
  // route reads. Sending the array raw would arrive as repeated keys.
  const query = {
    ...params,
    ...(Array.isArray(params.surface) ? { surface: params.surface.join(',') } : {}),
  }
  const response = await webClient.get<{ data: Conversation[] }>(
    `${AGENT_API_BASE}/conversations`,
    { params: query }
  )
  return response.data.data ?? []
}

/**
 * Open a conversation on one surface.
 *
 * Optional: the stream creates one when the request names none, so the first
 * message of a new conversation is a single round trip.
 */
export async function createConversation(
  payload: { surface?: AgentSurface; title?: string } = {}
): Promise<Conversation> {
  const response = await webClient.post<{ data: Conversation }>(
    `${AGENT_API_BASE}/conversations`,
    payload
  )
  return response.data.data
}

/**
 * One conversation and its newest messages, oldest first.
 *
 * A conversation belonging to somebody else answers 404, not 403, so a rejected
 * id says nothing about whether the row exists.
 *
 * @param through - An older message to reach back to, as a search result
 *   opens the chat on it.
 */
export async function getConversation(id: number, through?: number): Promise<ConversationDetail> {
  const response = await webClient.get<{
    data: Conversation
    messages: ChatMessage[]
    open_requests?: InboxItem[]
  }>(
    `${AGENT_API_BASE}/conversations/${id}`,
    through === undefined ? undefined : { params: { through } }
  )
  return {
    conversation: response.data.data,
    messages: response.data.messages ?? [],
    openRequests: response.data.open_requests ?? [],
  }
}

/** Move a chat to another model, or back to the default with null. */
export async function setConversationModel(
  id: number,
  modelId: number | null
): Promise<Conversation> {
  const response = await webClient.put<{ data: Conversation }>(
    `${AGENT_API_BASE}/conversations/${id}/model`,
    { model_id: modelId }
  )
  return response.data.data
}

/** The user's bots, the built-in bot, and the toolkits a bot can be given. */
export async function listBots(): Promise<BotListing> {
  const response = await webClient.get<{
    data: Bot[]
    builtin: BotListing['builtin']
    toolkits: BotToolkit[]
  }>(`${AGENT_API_BASE}/bots`)
  return {
    bots: response.data.data ?? [],
    builtin: response.data.builtin,
    toolkits: response.data.toolkits ?? [],
  }
}

export async function createBot(values: BotValues): Promise<Bot> {
  const response = await webClient.post<{ data: Bot }>(`${AGENT_API_BASE}/bots`, values)
  return response.data.data
}

/** Change the fields `values` names; the rest stay. */
export function updateBot(ref: number, values: BotValues): Promise<Bot>
export function updateBot(ref: BotRef, values: BotValues): Promise<AnyBot>
export async function updateBot(ref: BotRef, values: BotValues): Promise<AnyBot> {
  const response = await webClient.patch<{ data: AnyBot }>(`${AGENT_API_BASE}/bots/${ref}`, values)
  return response.data.data
}

/** Delete a bot. Its chats stay, under the built-in bot. */
export async function deleteBot(id: number): Promise<AgentAck> {
  const response = await webClient.delete<AgentAck>(`${AGENT_API_BASE}/bots/${id}`)
  return response.data
}

/** One field of a bot as the trader changed it. Values have secrets masked. */
export interface BotChange {
  id: number
  at: string
  actor: 'person' | 'bot'
  field: string
  summary: string
  /** The whole earlier instructions; one line for any other field. */
  before: string
  after: string
  /** Whether `before` is the exact earlier instructions, so the editor can put them back. */
  restorable: boolean
}

/** The bot's latest 50 changes, newest edit first. */
export async function getBotChanges(botId: BotRef): Promise<BotChange[]> {
  const response = await webClient.get<{ data: BotChange[] }>(
    `${AGENT_API_BASE}/bots/${botId}/changes`
  )
  return response.data.data
}

/** A bot's id, or `builtin` for the built-in bot, in a memory route. */
export type MemoryOwner = BotRef

/** A bot's memory: the notes every chat turn of that bot reads, as stored. */
export interface BotMemory {
  notes: string
  /** Named in a write, so a write made from an older copy is refused with 409. */
  revision: number
  lines: number
  bytes: number
  /** Entries moved out of the notes to make room. Only a search of its memory reads them. */
  archived: number
  /** What the trader asked the bot to forget. A search of past chats leaves these out. */
  forgotten: string[]
  max_lines: number
  max_bytes: number
}

/** One write to a bot's memory. Only the latest can be undone. */
export interface BotMemoryChange {
  id: number
  at: string
  actor: 'bot' | 'person' | 'undo'
  conversation_id: number | null
  summary: string
  /** The memory's revision once this write was stored. */
  revision: number
}

export async function getBotMemory(owner: MemoryOwner): Promise<BotMemory> {
  const response = await webClient.get<{ data: BotMemory }>(
    `${AGENT_API_BASE}/bots/${owner}/memory`
  )
  return response.data.data
}

/**
 * Store a bot's notes as the trader wrote them; 409 when they changed since
 * `revision`. `forgotten`, when given, is the forgotten list with some phrases
 * dropped; the server refuses any it does not hold.
 */
export async function saveBotMemory(
  owner: MemoryOwner,
  notes: string,
  revision: number,
  forgotten?: string[]
): Promise<BotMemory> {
  const response = await webClient.put<{ data: BotMemory }>(
    `${AGENT_API_BASE}/bots/${owner}/memory`,
    forgotten === undefined ? { notes, revision } : { notes, revision, forgotten }
  )
  return response.data.data
}

export async function getBotMemoryChanges(owner: MemoryOwner): Promise<BotMemoryChange[]> {
  const response = await webClient.get<{ data: BotMemoryChange[] }>(
    `${AGENT_API_BASE}/bots/${owner}/memory/changes`
  )
  return response.data.data
}

/**
 * Desktop: remove the list of changes. It holds the text of every note that was
 * ever changed, forgotten ones included. The memory itself stays.
 */
export async function clearBotMemoryChanges(owner: MemoryOwner): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/bots/${owner}/memory/changes`)
}

/** Put the memory back as it was before its latest change. */
export async function undoBotMemoryChange(
  owner: MemoryOwner,
  changeId: number,
  revision: number
): Promise<BotMemory> {
  const response = await webClient.post<{ data: BotMemory }>(
    `${AGENT_API_BASE}/bots/${owner}/memory/changes/${changeId}/undo`,
    { revision }
  )
  return response.data.data
}

/** A skill a bot learned: the trader's rules for one kind of task. */
export interface LearnedSkill {
  name: string
  description: string
  body: string
  /** Its write count, named when the trader deletes it. */
  revision: number
  /** Off keeps it out of the bot's prompt; it can still be changed or deleted. */
  enabled: boolean
}

/** One write to a bot's skills. Only the latest can be undone. */
export interface BotSkillChange {
  id: number
  at: string
  actor: 'bot' | 'person' | 'undo'
  conversation_id: number | null
  name: string
  summary: string
}

export async function getBotSkills(owner: MemoryOwner): Promise<LearnedSkill[]> {
  const response = await webClient.get<{ data: LearnedSkill[] }>(
    `${AGENT_API_BASE}/bots/${owner}/skills`
  )
  return response.data.data
}

/** Delete a skill at the revision the trader saw. Returns the skills left. */
export async function deleteBotSkill(
  owner: MemoryOwner,
  name: string,
  revision: number
): Promise<LearnedSkill[]> {
  const response = await webClient.delete<{ data: LearnedSkill[] }>(
    `${AGENT_API_BASE}/bots/${owner}/skills/${encodeURIComponent(name)}`,
    { data: { revision } }
  )
  return response.data.data
}

export async function getBotSkillChanges(owner: MemoryOwner): Promise<BotSkillChange[]> {
  const response = await webClient.get<{ data: BotSkillChange[] }>(
    `${AGENT_API_BASE}/bots/${owner}/skills/changes`
  )
  return response.data.data
}

/** Take back the bot's latest skill write. Returns the skills as they now are. */
export async function undoBotSkillChange(
  owner: MemoryOwner,
  changeId: number
): Promise<LearnedSkill[]> {
  const response = await webClient.post<{ data: LearnedSkill[] }>(
    `${AGENT_API_BASE}/bots/${owner}/skills/changes/${changeId}/undo`,
    {}
  )
  return response.data.data
}

/** A question or answer in a past chat that contains the text searched for. */
export interface MessageHit {
  conversation_id: number
  message_id: number
  role: 'user' | 'assistant'
  /** Set on a message OpenAlgo wrote; null for the trader's words and for an answer. */
  origin?: MessageOrigin | null
  created_at: string
  /** A line of the message around the match. */
  snippet: string
  /** Where the match is in `snippet`; a length of 0 marks none. */
  match_start: number
  match_length: number
  title: string | null
  bot_id: number | null
  surface: AgentSurface
  /** `trading` when its chat was opened beside the chart. */
  opened_on?: 'trading' | null
}

/** The fewest characters a search looks for; the server finds nothing for fewer. */
export const SEARCH_MIN_CHARS = 2

export interface SearchMessagesParams {
  q: string
  surface?: AgentSurface | readonly AgentSurface[]
  /** Clamped server side to between 1 and 100. Defaults to 40. */
  limit?: number
}

/** Questions and answers in the signed-in user's chats that contain `q`, newest first. */
export async function searchMessages(
  params: SearchMessagesParams,
  signal?: AbortSignal
): Promise<MessageHit[]> {
  const query = {
    ...params,
    ...(Array.isArray(params.surface) ? { surface: params.surface.join(',') } : {}),
  }
  const response = await webClient.get<{ data: MessageHit[] }>(
    `${AGENT_API_BASE}/conversations/search`,
    { params: query, signal }
  )
  return response.data.data ?? []
}

export interface TruncateResult {
  /** How many messages were removed, the edited one included. */
  removed: number
  /** How many agno runs were forgotten alongside them. */
  runs_forgotten: number
}

/**
 * Remove a message and everything after it, from both stores.
 *
 * This is the first half of editing a question: the answer that followed it,
 * and everything after that, has to go before the new question is asked, or the
 * thread reads as an edited question sitting above its old answer.
 *
 * The server truncates agno's session store as well as the transcript, so the
 * model stops seeing the superseded exchange. A purely local splice would look
 * identical here and silently leave the model answering the old question.
 */
export async function truncateConversation(
  conversationId: number,
  messageId: number
): Promise<TruncateResult> {
  const response = await webClient.delete<TruncateResult>(
    `${AGENT_API_BASE}/conversations/${conversationId}/messages/${messageId}`
  )
  return response.data
}

/**
 * Condense the conversation's earlier turns into a summary now.
 *
 * The chat's model writes it, so this waits for one model call. The latest
 * exchange stays word for word, and the whole transcript stays on screen.
 *
 * @returns The stored `compaction` row.
 */
export async function compactConversation(
  conversationId: number,
  modelId: number | null
): Promise<ChatMessage> {
  const response = await webClient.post<{ data: ChatMessage }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/compact`,
    modelId === null ? {} : { model_id: modelId }
  )
  return response.data.data
}

/** From here on the chat's model reads nothing above this line; answers the line's row. */
export async function startFresh(conversationId: number): Promise<ChatMessage> {
  const response = await webClient.post<{ data: ChatMessage }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/fresh-start`,
    {}
  )
  return response.data.data
}

/** Remove the chat's fresh start `messageId`, while no message follows it. */
export async function undoFreshStart(conversationId: number, messageId: number): Promise<void> {
  await webClient.post(`${AGENT_API_BASE}/conversations/${conversationId}/fresh-start/undo`, {
    message_id: messageId,
  })
}

/**
 * Delete a conversation and its messages. Its audit rows stay: they are a trade
 * record and they outlive the conversation the trade was typed into.
 */
export async function deleteConversation(id: number): Promise<AgentAck> {
  const response = await webClient.delete<AgentAck>(`${AGENT_API_BASE}/conversations/${id}`)
  return response.data
}

/**
 * Stop a running turn server side.
 *
 * Best effort, and success either way: a run that has already finished, or that
 * never existed, satisfies the caller's intent that it not continue, and a 404
 * would let the run id space be probed for what is live.
 */
export async function cancelRun(runId: string): Promise<CancelRunResult> {
  const response = await webClient.post<CancelRunResult>(
    `${AGENT_API_BASE}/chat/${encodeURIComponent(runId)}/cancel`
  )
  return response.data
}

/**
 * The message a failed agent call should show.
 *
 * Every route answers `{status: 'error', message}`, including the 409 setup
 * gate and the 429 rate limit, so the server's own sentence is almost always
 * the useful one. Falls back to the caller's own text.
 *
 * Desktop (D-024): never the transport's own text. The web fell back to it,
 * which put "Request failed with status code 409" or "Network Error" in front
 * of a trader; the caller's sentence says what failed in their words.
 */
export function agentErrorMessage(error: unknown, fallback: string): string {
  const wrapped = error as { response?: { data?: { message?: unknown } } } | null | undefined
  const fromServer = wrapped?.response?.data?.message
  if (typeof fromServer === 'string' && fromServer.trim()) return fromServer
  return fallback
}

// =============================================================================
// React Query Keys
// =============================================================================

export const agentQueryKeys = {
  all: ['agent'] as const,
  status: () => [...agentQueryKeys.all, 'status'] as const,
  catalog: () => [...agentQueryKeys.all, 'catalog'] as const,
  providers: () => [...agentQueryKeys.catalog(), 'providers'] as const,
  // Keyed on the exact request the response answers, so opening a second
  // provider's panel fetches instead of showing the first provider's models.
  catalogModels: (provider: string, chatOnly = true) =>
    [...agentQueryKeys.catalog(), 'models', provider, chatOnly] as const,
  models: () => [...agentQueryKeys.all, 'models'] as const,
  model: (id: number) => [...agentQueryKeys.models(), id] as const,
  // Under the models' own key, so whatever reads those again reads this again.
  modelCatalog: () => [...agentQueryKeys.models(), 'catalog'] as const,
  settings: () => [...agentQueryKeys.all, 'settings'] as const,
  inbox: () => [...agentQueryKeys.all, 'inbox'] as const,
  checkBacks: (conversationId: number) =>
    [...agentQueryKeys.all, 'check-backs', conversationId] as const,
  watches: (conversationId: number) => [...agentQueryKeys.all, 'watches', conversationId] as const,
  reportChannels: () => [...agentQueryKeys.all, 'report-channels'] as const,
  channels: () => [...agentQueryKeys.all, 'channels'] as const,
  usage: () => [...agentQueryKeys.all, 'usage'] as const,
  // One key for the whole web search config. Every mutation here (provider,
  // tunables, a stored key, a passing test that updates a key's last use)
  // answers with the same refreshed object, so one cache entry stays correct
  // and a second key would only be a second thing to invalidate.
  websearch: () => [...agentQueryKeys.all, 'websearch'] as const,
  // The registered external data servers. Static per release; the switch
  // itself lives on the settings key above.
  mcp: () => [...agentQueryKeys.all, 'mcp'] as const,
  // One key for the whole voice configuration, for the same reason: every
  // mutation (a tunable, the stored key, its removal) answers with the same
  // refreshed object, so one cache entry stays correct.
  voice: () => [...agentQueryKeys.all, 'voice'] as const,
  // One key for the subscription. The panel polls it while a sign-in is
  // pending, and the registry and the model picker read the same cache entry to
  // describe the credential a `chatgpt/` row runs on, which has no key of its
  // own to fingerprint.
  chatgpt: () => [...agentQueryKeys.all, 'chatgpt'] as const,
  conversations: (params: ListConversationsParams = {}) =>
    [...agentQueryKeys.all, 'conversations', params] as const,
  conversation: (id: number) => [...agentQueryKeys.all, 'conversations', id] as const,
  search: (params: SearchMessagesParams) => [...agentQueryKeys.all, 'search', params] as const,
  queue: (conversationId: number) => [...agentQueryKeys.all, 'queue', conversationId] as const,
  bots: () => [...agentQueryKeys.all, 'bots'] as const,
  botMemory: (owner: MemoryOwner) => [...agentQueryKeys.bots(), 'memory', owner] as const,
  botChanges: (botId: BotRef) => [...agentQueryKeys.bots(), 'changes', botId] as const,
  botMemoryChanges: (owner: MemoryOwner) =>
    [...agentQueryKeys.botMemory(owner), 'changes'] as const,
  botSkills: (owner: MemoryOwner) => [...agentQueryKeys.bots(), 'skills', owner] as const,
  botSkillChanges: (owner: MemoryOwner) => [...agentQueryKeys.botSkills(owner), 'changes'] as const,
}

/** A channel a routine's results may also go to. */
export type ReportChannel = 'telegram' | 'whatsapp' | 'slack' | 'discord'

/**
 * Where each Slack or Discord of a `send_to` reaches the trader: their `direct` message with
 * the bot, or the `webhook` of the alert channel.
 */
export type SendPlaces = Partial<Record<ReportChannel, 'direct' | 'webhook'>>

/** A time the bot set to come back to a chat: one waiting, or one that failed. */
export interface CheckBack {
  id: number
  conversation_id: number
  /** The bot of its chat; null for the built-in bot. */
  bot_id: number | null
  note: string
  /** UTC ISO. */
  due_at: string
  /** A paused one does not start, even once due; resumed, it starts on the next check. */
  status: 'pending' | 'paused' | 'starting' | 'failed'
  /** Why a failed one failed. */
  outcome: string | null
  created_at: string
  /** The channels its answer also goes to; empty when it stays in this chat. */
  send_to: ReportChannel[]
  send_places?: SendPlaces
  /** How each channel took its answer: `delivered` or why it failed. */
  sent: Partial<Record<ReportChannel, string>> | null
}

/** A price or an order the bot watches in a chat: one still on, or one that ended unmet. */
export interface Watch {
  id: number
  conversation_id: number
  /** The bot of its chat; null for the built-in bot. */
  bot_id: number | null
  symbol: string
  exchange: string
  /** Set on an order watch, which its order's update ends rather than a price. */
  orderid: string | null
  /** A price watch is met at or past `level`; an order watch has `order` and level 0. */
  condition: 'above' | 'below' | 'order'
  level: number
  note: string
  /** A paused one is not checked, and still ends at `expires_at`. */
  status: 'watching' | 'paused' | 'expired'
  /** The price when it was set; null when it could not be read then. */
  set_price: number | null
  last_price: number | null
  /** UTC ISO. */
  expires_at: string
  created_at: string
  /** The channels its answer also goes to; empty when it stays in this chat. */
  send_to: ReportChannel[]
  send_places?: SendPlaces
}

export async function listWatches(conversationId: number): Promise<Watch[]> {
  const response = await webClient.get<{ data: Watch[] }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/watches`
  )
  return response.data.data ?? []
}

/** Stop a watch, or clear one that ended unmet. */
export async function cancelWatch(conversationId: number, watchId: number): Promise<void> {
  await webClient.delete(`${AGENT_API_BASE}/conversations/${conversationId}/watches/${watchId}`)
}

export async function listCheckBacks(conversationId: number): Promise<CheckBack[]> {
  const response = await webClient.get<{ data: CheckBack[] }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/check-backs`
  )
  return response.data.data ?? []
}

/** Change where a waiting check-back's answer also goes. */
export async function changeCheckBackSendTo(
  conversationId: number,
  checkBackId: number,
  sendTo: ReportChannel[]
): Promise<void> {
  await webClient.patch(
    `${AGENT_API_BASE}/conversations/${conversationId}/check-backs/${checkBackId}`,
    { send_to: sendTo }
  )
}

/** Change where a watch's answer also goes. */
export async function changeWatchSendTo(
  conversationId: number,
  watchId: number,
  sendTo: ReportChannel[]
): Promise<void> {
  await webClient.patch(`${AGENT_API_BASE}/conversations/${conversationId}/watches/${watchId}`, {
    send_to: sendTo,
  })
}

/** Cancel a waiting check-back, or clear a failed one. */
export async function cancelCheckBack(conversationId: number, checkBackId: number): Promise<void> {
  await webClient.delete(
    `${AGENT_API_BASE}/conversations/${conversationId}/check-backs/${checkBackId}`
  )
}

/** The channels set up now, which a routine's "Also send to" may choose. */
export async function listReportChannels(): Promise<ReportChannel[]> {
  const response = await webClient.get<{ data: ReportChannel[] }>(
    `${AGENT_API_BASE}/routines/send-to`
  )
  return response.data.data ?? []
}

/** The questions waiting in a chat, oldest first. */
export async function listQueued(conversationId: number): Promise<QueuedMessage[]> {
  const response = await webClient.get<{ data: QueuedMessage[] }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/queue`
  )
  return response.data.data ?? []
}

/** Remove a waiting question. 404 when it was sent in the meantime. */
export async function deleteQueued(
  conversationId: number,
  queuedId: number
): Promise<QueuedMessage[]> {
  const response = await webClient.delete<{ data: QueuedMessage[] }>(
    `${AGENT_API_BASE}/conversations/${conversationId}/queue/${queuedId}`
  )
  return response.data.data ?? []
}

/**
 * Record one finalised line of a spoken conversation.
 *
 * Fire and forget. The line goes to `ag_audit`, which is where what was said
 * out loud belongs: the speech model paraphrases what it is given, so the words
 * heard and the words the agent wrote are two records of one turn. A failure to
 * record never interrupts the conversation.
 *
 * @param role - `trader` for the microphone, `agent` for what was spoken back.
 * @param text - The transcribed line.
 * @param conversationId - The conversation it belongs to, when there is one.
 * @param botId - The bot of the chat the first line opens; null for the built-in one.
 */
export async function recordVoiceTranscript(
  role: 'trader' | 'agent',
  text: string,
  conversationId: number | null,
  botId: number | null
): Promise<number | null> {
  try {
    const response = await webClient.post<{ data?: { conversation_id?: number | null } }>(
      `${VOICE_BASE}/transcript`,
      { role, text, conversation_id: conversationId, bot_id: botId }
    )
    // The first line of a spoken session opens a thread, and the id comes back
    // so the rest of the session lands in it rather than opening one per line.
    return response.data?.data?.conversation_id ?? null
  } catch {
    // Evidence is worth having, but not at the cost of the conversation.
    return null
  }
}
