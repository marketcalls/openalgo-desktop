/**
 * The web's `webSearchRouting.test.ts` (web #2999), with the desktop's own
 * rule that a chosen DuckDuckGo is asked first (the tool's side of it is
 * `src-tauri/src/agent/websearch/tests/chain.rs` and `tests/research.rs`).
 */

import { describe, expect, it } from 'vitest'
import type { WebSearchConfig, WebSearchProvider } from '@/api/agent'
import {
  fetchRoutingState,
  researchRoutingState,
  searchRoutingState,
  withoutKey,
} from './webSearchRouting'

const LABELS: Record<WebSearchProvider['id'], string> = {
  duckduckgo: 'DuckDuckGo',
  exa: 'Exa',
  firecrawl: 'Firecrawl',
  perplexity: 'Perplexity',
  serpapi: 'SerpApi',
  tavily: 'Tavily',
  tinyfish: 'TinyFish',
}

function config(chosen: WebSearchProvider['id'], keys: WebSearchProvider['id'][]): WebSearchConfig {
  const ids = Object.keys(LABELS) as WebSearchProvider['id'][]
  return {
    provider: chosen,
    fetch_provider: 'firecrawl',
    fetch_direct: false,
    providers: ids.map((id) => ({
      id,
      label: LABELS[id],
      needs_key: id !== 'duckduckgo',
      result_kind: id === 'perplexity' ? 'answer' : 'links',
      fetch: ['exa', 'firecrawl', 'tinyfish'].includes(id),
      research: ['exa', 'perplexity'].includes(id),
      ready: id === 'duckduckgo' || keys.includes(id),
    })),
  } as WebSearchConfig
}

describe('searchRoutingState', () => {
  it('says DuckDuckGo when nothing is set up', () => {
    expect(searchRoutingState(config('duckduckgo', []))).toEqual({
      text: 'Link searches run on DuckDuckGo, which needs no key.',
      warn: false,
    })
  })

  it('keeps a chosen DuckDuckGo first and names the one behind it', () => {
    expect(searchRoutingState(config('duckduckgo', ['exa', 'tinyfish'])).text).toBe(
      'Link searches run on DuckDuckGo, which needs no key. Exa is asked only when DuckDuckGo fails.'
    )
    expect(searchRoutingState(config('duckduckgo', ['serpapi'])).text).toBe(
      'Link searches run on DuckDuckGo, which needs no key. SerpApi is asked only when DuckDuckGo fails.'
    )
    // With several keys SerpApi comes after the others.
    expect(searchRoutingState(config('duckduckgo', ['serpapi', 'tinyfish'])).text).toContain(
      'TinyFish is asked only when DuckDuckGo fails.'
    )
  })

  it('names the chosen provider before the others', () => {
    expect(searchRoutingState(config('exa', ['exa', 'tavily'])).text).toBe(
      'Link searches run on Exa.'
    )
    expect(searchRoutingState(config('serpapi', ['serpapi', 'tavily'])).text).toBe(
      'Link searches run on SerpApi.'
    )
  })

  it('warns when the chosen provider has no key and names who answers instead', () => {
    expect(searchRoutingState(config('firecrawl', ['exa', 'tavily']))).toEqual({
      text: 'Firecrawl is selected but no Firecrawl key is stored, so link searches run on Tavily.',
      warn: true,
    })
    expect(searchRoutingState(config('exa', [])).text).toMatch(/run on DuckDuckGo\.$/)
  })

  it('names who finds links while Perplexity is chosen', () => {
    expect(searchRoutingState(config('perplexity', ['perplexity', 'exa'])).text).toBe(
      'Link searches run on Exa.'
    )
    expect(searchRoutingState(config('perplexity', ['perplexity'])).text).toBe(
      'Link searches run on DuckDuckGo.'
    )
  })
})

describe('researchRoutingState', () => {
  it.each([
    ['duckduckgo', [], 'A written answer with its sources needs an Exa or Perplexity key.'],
    ['duckduckgo', ['exa'], 'Questions are answered with their sources by Exa.'],
    [
      'duckduckgo',
      ['exa', 'perplexity'],
      'Questions are answered with their sources by Perplexity.',
    ],
    ['exa', ['exa', 'perplexity'], 'Questions are answered with their sources by Exa.'],
  ] as const)('with %s chosen and keys for %j', (chosen, keys, text) => {
    expect(researchRoutingState(config(chosen, [...keys])).text).toBe(text)
  })
})

describe('fetchRoutingState', () => {
  it('reads from this computer when there is no key', () => {
    expect(fetchRoutingState({ ...config('duckduckgo', ['tavily']), fetch_direct: true })).toEqual({
      text:
        'Pages are read from this computer. A page that needs a browser to show its text reads ' +
        'better with an Exa, Firecrawl or TinyFish key, which is then tried first.',
      warn: false,
    })
  })

  it('says plainly that no page can be opened with no key and that off', () => {
    const state = fetchRoutingState(config('duckduckgo', ['tavily']))
    expect(state.warn).toBe(true)
    expect(state.text).toMatch(
      /no Exa, Firecrawl or TinyFish key and reading from this computer is off/
    )
  })

  it('names the provider with a key first and this computer after it', () => {
    const keys = (...ids: WebSearchProvider['id'][]) => ({
      ...config('duckduckgo', ids),
      fetch_direct: true,
    })
    expect(fetchRoutingState(keys('firecrawl')).text).toBe(
      'Pages are opened with Firecrawl, then from this computer if that fails.'
    )
    expect(fetchRoutingState(keys('tinyfish')).text).toBe(
      'Firecrawl is chosen for opening pages but has no key, so TinyFish is used instead, ' +
        'then from this computer if that fails.'
    )
  })

  it('names the chosen page provider, or who opens pages in its place', () => {
    expect(fetchRoutingState(config('duckduckgo', ['exa', 'firecrawl'])).text).toBe(
      'Pages are opened with Firecrawl.'
    )
    expect(fetchRoutingState(config('duckduckgo', ['tinyfish', 'exa'])).text).toBe(
      'Firecrawl is chosen for opening pages but has no key, so Exa is used instead.'
    )
  })
})

describe('withoutKey', () => {
  const remove = (chosen: WebSearchProvider['id'], keys: WebSearchProvider['id'][]) => {
    const before = config(chosen, keys)
    return withoutKey(before, before.providers.find((entry) => entry.id === 'exa')!)
  }

  it('names who takes over each job', () => {
    expect(remove('exa', ['exa', 'perplexity', 'tinyfish'])).toBe(
      'Exa is selected but no Exa key is stored, so link searches run on TinyFish. ' +
        'Firecrawl is chosen for opening pages but has no key, so TinyFish is used instead. ' +
        'Questions are answered with their sources by Perplexity.'
    )
  })

  it('says what stops when no other key can do the job', () => {
    const text = remove('duckduckgo', ['exa'])

    expect(text).toMatch(/^Link searches run on DuckDuckGo, which needs no key\. The agent cannot/)
    expect(text).toMatch(/A written answer with its sources needs an Exa or Perplexity key\.$/)
  })
})
