/**
 * The one line each row of the agent settings page shows, and what its button
 * says. Pure readings of what the server answered, so the line and the details
 * under it cannot disagree.
 *
 * Desktop: the web's file also words engines and the backup model;
 * each comes with its section. Who answers a web search is
 * worded by `@/lib/agent/webSearchRouting`, where the desktop's own order
 * (a chosen DuckDuckGo stays first) lives.
 */

import type {
  AgentModel,
  AgentSettings,
  ChannelListing,
  ChatAppKind,
  ChatGptStatus,
  VoiceConfig,
  WebSearchConfig,
} from '@/api/agent'
import { linkProviderLabel } from '@/lib/agent/webSearchRouting'
import type { ChatGptPanelState } from './chatGptSignIn'

/** A row's one line: a few plain words, with a dot when it is ready or needs the trader. */
export interface RowStatus {
  tone: 'ready' | 'attention' | null
  text: string
}

/** What a row's button says: Manage once it works, Set up while it does not. */
export type RowAction = 'Set up' | 'Manage'

function withAccount(text: string, account: string | null | undefined): string {
  return account ? `${text} · ${account}` : text
}

export function chatGptStatus(
  state: ChatGptPanelState,
  status: ChatGptStatus | undefined
): { status: RowStatus; action: RowAction } {
  switch (state) {
    case 'signed_in':
      return {
        status: { tone: 'ready', text: withAccount('Signed in', status?.email) },
        action: 'Manage',
      }
    case 'waiting':
      return { status: { tone: null, text: 'Signing in…' }, action: 'Set up' }
    case 'loading':
      return { status: { tone: null, text: 'Checking' }, action: 'Set up' }
    case 'unavailable':
      return { status: { tone: 'attention', text: 'Could not be checked' }, action: 'Set up' }
    default:
      return { status: { tone: null, text: 'Not signed in' }, action: 'Set up' }
  }
}

export function modelsStatus(models: AgentModel[] | undefined): {
  status: RowStatus
  action: RowAction
} {
  if (!models) return { status: { tone: null, text: 'Checking' }, action: 'Manage' }
  if (models.length === 0) return { status: { tone: null, text: 'None yet' }, action: 'Set up' }
  const count = models.length === 1 ? '1 model' : `${models.length} models`
  const fallback = models.find((model) => model.is_default)
  return {
    status: {
      tone: models.some((model) => model.enabled) ? 'ready' : null,
      text: fallback ? `${count} · ${fallback.display_name} by default` : count,
    },
    action: 'Manage',
  }
}

/** The Telegram chat app's line: the account it is paired with, or what pairing needs. */
export function telegramStatus(listing: ChannelListing | undefined, failed: boolean): RowStatus {
  if (failed) return { tone: 'attention', text: 'Could not read the chat apps' }
  if (!listing) return { tone: null, text: 'Checking' }
  const paired = listing.channels.find((channel) => channel.kind === 'telegram')
  if (paired && !paired.enabled) return { tone: 'attention', text: `Paused · ${paired.label}` }
  if (paired) return { tone: 'ready', text: `Paired · ${paired.label}` }
  if (!listing.telegram.running)
    return { tone: 'attention', text: "Not paired · Start OpenAlgo's Telegram bot first" }
  return { tone: null, text: 'Not paired' }
}

/** The WhatsApp chat app's line: whether it is on, or what turning it on needs. */
export function whatsappStatus(listing: ChannelListing | undefined, failed: boolean): RowStatus {
  if (failed) return { tone: 'attention', text: 'Could not read the chat apps' }
  if (!listing) return { tone: null, text: 'Checking' }
  const { linked, yours, running } = listing.whatsapp
  const paired = listing.channels.find((channel) => channel.kind === 'whatsapp')
  if (paired && yours) {
    if (!paired.enabled) return { tone: 'attention', text: `Paused · ${paired.label}` }
    return running
      ? { tone: 'ready', text: `On · ${paired.label}` }
      : { tone: 'attention', text: "On · OpenAlgo's WhatsApp bot is stopped" }
  }
  if (!linked) return { tone: null, text: 'Off · Link WhatsApp first' }
  if (!yours) return { tone: null, text: 'Off · Linked by another user' }
  return { tone: null, text: 'Off' }
}

/** A Slack or Discord chat app's line: connected and paired, or what it needs next. */
export function chatAppStatus(
  kind: ChatAppKind,
  listing: ChannelListing | undefined,
  failed: boolean
): RowStatus {
  if (failed) return { tone: 'attention', text: 'Could not read the chat apps' }
  if (!listing) return { tone: null, text: 'Checking' }
  const app = listing[kind]
  if (app.tokens === 'unreadable') return { tone: 'attention', text: 'Connect again' }
  if (app.tokens === 'partial' || (app.tokens === 'missing' && app.running)) {
    return { tone: 'attention', text: 'Not fully disconnected' }
  }
  if (app.tokens !== 'set') return { tone: null, text: 'Not connected' }
  if (app.problem) return { tone: 'attention', text: `Not connected · ${app.problem}` }
  if (!app.running) return { tone: 'attention', text: 'Not connected' }
  const paired = listing.channels.find((channel) => channel.kind === kind)
  if (paired && !paired.enabled) return { tone: 'attention', text: `Paused · ${paired.label}` }
  if (paired) return { tone: 'ready', text: `Paired · ${paired.label}` }
  return { tone: null, text: 'Connected · Not paired' }
}

/** `analyzeMode` is null while the platform's mode is unknown. */
export function tradingStatus(enabled: boolean, analyzeMode: boolean | null): RowStatus {
  if (!enabled) return { tone: null, text: 'Off' }
  if (analyzeMode === false)
    return { tone: 'attention', text: 'On · Live: approved orders reach your broker' }
  if (analyzeMode === true)
    return { tone: 'ready', text: 'On · Analyzer mode: orders stay in the sandbox' }
  return { tone: 'ready', text: 'On' }
}

/** Desktop: the order limits' line, the two a trader looks for first. */
export function limitsStatus(settings: AgentSettings | undefined): RowStatus {
  if (!settings) return { tone: null, text: 'Checking' }
  if (settings.max_orders_per_session === 0) {
    return { tone: 'attention', text: 'No orders: the limit for one chat is 0' }
  }
  const orders =
    settings.max_orders_per_session === 1 ? '1 order' : `${settings.max_orders_per_session} orders`
  const limit = Number(settings.max_order_value)
  const value = limit.toLocaleString('en-IN', {
    style: 'currency',
    currency: 'INR',
    minimumFractionDigits: Number.isInteger(limit) ? 0 : 2,
    maximumFractionDigits: 2,
  })
  const where = settings.require_analyzer_mode ? ' · Only in analyzer mode' : ''
  return { tone: null, text: `Up to ${orders} a chat, ${value} each${where}` }
}

/** Desktop: whose instructions the agent works from. */
export function instructionsStatus(settings: AgentSettings | undefined): RowStatus {
  if (!settings) return { tone: null, text: 'Checking' }
  const own = settings.system_prompt?.trim().length ?? 0
  return own === 0
    ? { tone: null, text: 'Built-in instructions' }
    : { tone: 'ready', text: `Your own, ${own.toLocaleString('en-IN')} characters` }
}

export function voiceStatus(config: VoiceConfig | undefined): {
  status: RowStatus
  action: RowAction
} {
  if (!config) return { status: { tone: null, text: 'Checking' }, action: 'Set up' }
  if (!config.voice_enabled) return { status: { tone: null, text: 'Off' }, action: 'Set up' }
  if (!config.key.has_value) {
    return { status: { tone: 'attention', text: 'Needs an OpenAI key' }, action: 'Set up' }
  }
  return { status: { tone: 'ready', text: 'On' }, action: 'Manage' }
}

export function webSearchStatus(config: WebSearchConfig | undefined): RowStatus {
  if (!config) return { tone: null, text: 'Checking' }
  const chosen = config.providers.find((entry) => entry.id === config.provider)
  const name =
    chosen?.result_kind === 'answer' && chosen.ready ? chosen.label : linkProviderLabel(config)
  return { tone: 'ready', text: config.fetch_ready ? `${name} · Reads whole pages` : name }
}

const usd = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' })

/**
 * The monthly spend limit's line.
 *
 * @param limit - The stored limit in dollars; zero is no limit.
 * @param spent - This month's metered spend, or undefined before it is read.
 */
export function spendStatus(limit: number, spent: number | undefined): RowStatus {
  if (limit <= 0) {
    return {
      tone: null,
      text: spent === undefined ? 'Off' : `Off. ${usd.format(spent)} spent this month`,
    }
  }
  if (spent === undefined) return { tone: null, text: `${usd.format(limit)} a month` }
  return {
    tone: spent >= limit ? 'attention' : 'ready',
    text: `${usd.format(spent)} of ${usd.format(limit)} this month`,
  }
}
