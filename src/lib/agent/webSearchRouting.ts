/**
 * Who answers each web job of the Agent (finding pages, opening a page, a
 * written answer with its sources), in the sentences the Web search panel
 * (`components/agent/config/WebSearchPanel.tsx`) shows. Ported from the web's
 * `components/agent/config/settingsStatus.ts` (web #2999).
 *
 * The orders are the tools' own (`src-tauri/src/agent/websearch/mod.rs`), so
 * the page names the provider that is really asked.
 *
 * Two desktop differences:
 * - With DuckDuckGo chosen, DuckDuckGo is asked first and a provider with a
 *   key only when DuckDuckGo failed; the web asks the one with a key first.
 *   So a key stored for opening pages does not turn every search into a paid
 *   one (`src-tauri/src/agent/tools/websearch/search.rs`).
 * - The desktop has no reading of a page without a provider yet, so a page
 *   needs a key.
 */

import type { WebSearchConfig, WebSearchProvider, WebSearchProviderId } from '@/api/agent'

/** The keyed link providers, in the order the agent turns to them. */
const LINK_ORDER: readonly WebSearchProviderId[] = [
  'tavily',
  'exa',
  'firecrawl',
  'tinyfish',
  'serpapi',
]

/** The research providers, in the order the agent turns to them. */
const RESEARCH_ORDER: readonly WebSearchProviderId[] = ['perplexity', 'exa']

/** The page providers, in the order the agent turns to them. */
const FETCH_ORDER: readonly WebSearchProviderId[] = ['exa', 'firecrawl', 'tinyfish']

export interface RoutingState {
  text: string
  warn: boolean
}

function providerOf(config: WebSearchConfig, id: WebSearchProviderId) {
  return config.providers.find((entry) => entry.id === id)
}

/** The first provider with a key, the chosen one before the others. */
function firstReady(
  config: WebSearchConfig,
  order: readonly WebSearchProviderId[],
  chosen: WebSearchProviderId
) {
  return [...order]
    .sort((a, b) => Number(b === chosen) - Number(a === chosen))
    .map((id) => providerOf(config, id))
    .find((entry) => entry?.ready)
}

/** Who is asked first for a link search. */
export function linkProviderLabel(config: WebSearchConfig): string {
  if (providerOf(config, config.provider)?.needs_key === false) return 'DuckDuckGo'
  return firstReady(config, LINK_ORDER, config.provider)?.label ?? 'DuckDuckGo'
}

/** What the saved configuration does with a link search, naming who answers it. */
export function searchRoutingState(config: WebSearchConfig): RoutingState {
  const chosen = providerOf(config, config.provider)
  const keyed = firstReady(config, LINK_ORDER, config.provider)?.label
  if (chosen?.needs_key === false) {
    const behind = keyed ? ` ${keyed} is asked only when DuckDuckGo fails.` : ''
    return {
      text: `Link searches run on DuckDuckGo, which needs no key.${behind}`,
      warn: false,
    }
  }
  const answers = keyed ?? 'DuckDuckGo'
  if (chosen && !chosen.ready) {
    return {
      text: `${chosen.label} is selected but no ${chosen.label} key is stored, so link searches run on ${answers}.`,
      warn: true,
    }
  }
  return { text: `Link searches run on ${answers}.`, warn: false }
}

/** Who answers a question that wants a written answer with its sources. */
export function researchRoutingState(config: WebSearchConfig): RoutingState {
  const first = firstReady(config, RESEARCH_ORDER, config.provider)
  return first
    ? { text: `Questions are answered with their sources by ${first.label}.`, warn: false }
    : {
        text: 'A written answer with its sources needs an Exa or Perplexity key.',
        warn: false,
      }
}

/**
 * What the saved configuration does when the agent opens a page. With no key
 * and reading from this computer off, the trader is told plainly that pages
 * cannot be read, and what to do about it, before a chat answer says so.
 */
export function fetchRoutingState(config: WebSearchConfig): RoutingState {
  const chosen = providerOf(config, config.fetch_provider)
  const first = firstReady(config, FETCH_ORDER, config.fetch_provider)
  if (!first) {
    return config.fetch_direct
      ? {
          text:
            'Pages are read from this computer. A page that needs a browser to show its text ' +
            'reads better with an Exa, Firecrawl or TinyFish key, which is then tried first.',
          warn: false,
        }
      : {
          text:
            'The agent cannot open pages: there is no Exa, Firecrawl or TinyFish key and reading ' +
            'from this computer is off. Until one is set it can search but only read the short ' +
            'extracts.',
          warn: true,
        }
  }
  const behind = config.fetch_direct ? ', then from this computer if that fails' : ''
  if (chosen && !chosen.ready) {
    return {
      text: `${chosen.label} is chosen for opening pages but has no key, so ${first.label} is used instead${behind}.`,
      warn: false,
    }
  }
  return { text: `Pages are opened with ${first.label}${behind}.`, warn: false }
}

/** Who takes over each job of a provider once its key is removed. */
export function withoutKey(config: WebSearchConfig, removed: WebSearchProvider): string {
  const after = {
    ...config,
    providers: config.providers.map((entry) =>
      entry.id === removed.id ? { ...entry, has_api_key: false, ready: false } : entry
    ),
  }
  return [
    removed.result_kind === 'links' ? searchRoutingState(after) : null,
    removed.fetch ? fetchRoutingState(after) : null,
    removed.research ? researchRoutingState(after) : null,
  ]
    .flatMap((state) => (state ? [state.text] : []))
    .join(' ')
}
