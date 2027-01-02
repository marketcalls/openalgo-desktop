/**
 * The web search panel: what it says the saved configuration does, that a
 * key is write only, the test result card, and (web 46af9591f) the page
 * fetch provider and the preferred sources for company figures.
 *
 * Who the routing sentences name is tested in `lib/agent/webSearchRouting.test.ts`;
 * here that the panel shows them for the saved configuration.
 */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactElement } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { WebSearchConfig, WebSearchConfigResponse, WebSearchProvider } from '@/api/agent'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import { WebSearchPanel } from './WebSearchPanel'

let answer: WebSearchConfigResponse
const testProvider = vi.fn()
const setKey = vi.fn()
const update = vi.fn()

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  getWebSearchConfig: async () => answer,
  testWebSearchProvider: (provider: string, key?: string) => testProvider(provider, key),
  setWebSearchKey: (provider: string, key: string) => setKey(provider, key),
  updateWebSearchConfig: (values: unknown) => update(values),
}))

function provider(
  id: WebSearchProvider['id'],
  overrides: Partial<WebSearchProvider> = {}
): WebSearchProvider {
  const base: Record<string, WebSearchProvider> = {
    duckduckgo: {
      id: 'duckduckgo',
      label: 'DuckDuckGo',
      needs_key: false,
      result_kind: 'links',
      tool: 'web_search',
      description: 'Keyless and the default.',
      fetch: false,
      research: false,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: true,
    },
    exa: {
      id: 'exa',
      label: 'Exa',
      needs_key: true,
      result_kind: 'links',
      tool: 'web_search',
      description: 'A search engine made for AI.',
      fetch: true,
      research: true,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
    tavily: {
      id: 'tavily',
      label: 'Tavily',
      needs_key: true,
      result_kind: 'links',
      tool: 'web_search',
      description: 'A paid search API.',
      fetch: false,
      research: false,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
    perplexity: {
      id: 'perplexity',
      label: 'Perplexity',
      needs_key: true,
      result_kind: 'answer',
      tool: 'web_research',
      description: 'Answers a question from current sources.',
      fetch: false,
      research: true,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
    serpapi: {
      id: 'serpapi',
      label: 'SerpApi',
      needs_key: true,
      result_kind: 'links',
      tool: 'web_search',
      description: 'Returns links and snippets from Google search results.',
      fetch: false,
      research: false,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
    firecrawl: {
      id: 'firecrawl',
      label: 'Firecrawl',
      needs_key: true,
      result_kind: 'links',
      tool: 'web_search',
      description: 'Searches the web and reads a whole page.',
      fetch: true,
      research: false,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
    tinyfish: {
      id: 'tinyfish',
      label: 'TinyFish',
      needs_key: true,
      result_kind: 'links',
      tool: 'web_search',
      description: 'Searches the web and reads a whole page as text.',
      fetch: true,
      research: false,
      has_api_key: false,
      api_key_fingerprint: null,
      api_key_last_used_at: null,
      ready: false,
    },
  }
  return { ...base[id], ...overrides }
}

const SOURCES = ['screener.in', 'scanx.trade', 'tickertape.in']

function config(overrides: Partial<WebSearchConfig> = {}): WebSearchConfig {
  return {
    provider: 'duckduckgo',
    fetch_provider: 'firecrawl',
    fetch_direct: false,
    fetch_ready: false,
    preferred_sources: SOURCES,
    perplexity_model: 'openai/gpt-5.6-luna',
    max_calls_per_turn: 10,
    daily_cap: 200,
    usage: { date: '2026-10-27', count: 3, remaining: 197 },
    providers: [
      provider('duckduckgo'),
      provider('exa'),
      provider('firecrawl'),
      provider('perplexity'),
      provider('tavily'),
      provider('tinyfish'),
    ],
    ...overrides,
  }
}

function respond(c: WebSearchConfig) {
  answer = {
    data: c,
    defaults: {
      provider: 'duckduckgo',
      fetch_provider: 'firecrawl',
      fetch_direct: true,
      preferred_sources: SOURCES,
      perplexity_model: 'openai/gpt-5.6-luna',
      max_calls_per_turn: 10,
      daily_cap: 200,
    },
  }
}

function wrap(node: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}>{node}</QueryClientProvider>)
}

beforeEach(() => {
  respond(config())
  testProvider.mockReset()
  setKey.mockReset()
  update.mockReset()
})

describe('WebSearchPanel routing', () => {
  it('says DuckDuckGo answers out of the box', async () => {
    wrap(<WebSearchPanel />)
    expect(
      await screen.findByText('Link searches run on DuckDuckGo, which needs no key.')
    ).toBeInTheDocument()
    expect(
      screen.getByText('A written answer with its sources needs an Exa or Perplexity key.')
    ).toBeInTheDocument()
    expect(screen.getByText(/197 of 200/)).toBeInTheDocument()
  })

  it('names who finds links and who answers questions once keys are stored', async () => {
    respond(
      config({
        provider: 'perplexity',
        providers: [
          provider('duckduckgo'),
          provider('exa', { has_api_key: true, ready: true }),
          provider('perplexity', { has_api_key: true, ready: true }),
          provider('tavily'),
        ],
      })
    )
    wrap(<WebSearchPanel />)
    expect(await screen.findByText('Link searches run on Exa.')).toBeInTheDocument()
    expect(
      screen.getByText('Questions are answered with their sources by Perplexity.')
    ).toBeInTheDocument()
  })

  it('shows all three jobs of an Exa key', async () => {
    respond(config({ providers: [provider('exa')] }))
    wrap(<WebSearchPanel />)
    for (const job of ['web_search', 'web_fetch', 'web_research']) {
      expect(await screen.findByText(job)).toBeInTheDocument()
    }
  })

  it('warns when a cap of zero turns web search off', async () => {
    respond(config({ daily_cap: 0, usage: { date: '2026-10-27', count: 0, remaining: 0 } }))
    wrap(<WebSearchPanel />)
    expect(
      await screen.findByText(
        'The daily cap is 0, so the agent will not search or open web pages at all.'
      )
    ).toBeInTheDocument()
  })
})

describe('WebSearchPanel page fetch', () => {
  it('says plainly that pages cannot be read, until this computer reads them', async () => {
    update.mockResolvedValue(config({ fetch_direct: true, fetch_ready: true }))
    wrap(<WebSearchPanel />)
    expect(
      await screen.findByText(
        'The agent cannot open pages: there is no Exa, Firecrawl or TinyFish key and reading ' +
          'from this computer is off. Until one is set it can search but only read the short ' +
          'extracts.'
      )
    ).toBeInTheDocument()

    await userEvent.click(screen.getByRole('switch', { name: 'Read pages from this computer' }))

    expect(update).toHaveBeenCalledWith({ fetch_direct: true })
    expect(await screen.findByText(/^Pages are read from this computer\./)).toBeInTheDocument()
  })

  it('names the provider that opens pages, and the other one when the chosen has no key', async () => {
    respond(
      config({
        fetch_ready: true,
        providers: [
          provider('duckduckgo'),
          provider('tavily'),
          provider('perplexity'),
          provider('firecrawl'),
          provider('tinyfish', { has_api_key: true, ready: true }),
        ],
      })
    )
    wrap(<WebSearchPanel />)
    expect(
      await screen.findByText(
        'Firecrawl is chosen for opening pages but has no key, so TinyFish is used instead.'
      )
    ).toBeInTheDocument()
  })

  it('saves the preferred sources as a list, and an empty box turns them off', async () => {
    update.mockResolvedValue(config({ preferred_sources: ['scanx.trade', 'screener.in'] }))
    wrap(<WebSearchPanel />)
    const box = await screen.findByLabelText('Preferred sources for company figures')
    expect(box).toHaveValue('screener.in, scanx.trade, tickertape.in')
    await userEvent.clear(box)
    await userEvent.type(box, 'scanx.trade screener.in')
    await userEvent.click(screen.getByRole('button', { name: /Save settings/ }))
    await waitFor(() =>
      expect(update).toHaveBeenCalledWith({ preferred_sources: ['scanx.trade', 'screener.in'] })
    )
    await waitFor(() => expect(box).toHaveValue('scanx.trade, screener.in'))
    update.mockClear()
    update.mockResolvedValue(config({ preferred_sources: [] }))
    await userEvent.clear(box)
    await userEvent.click(screen.getByRole('button', { name: /Save settings/ }))
    await waitFor(() => expect(update).toHaveBeenCalledWith({ preferred_sources: [] }))
  })
})

describe('WebSearchPanel keys', () => {
  // The web's case (openalgo#3029).
  it('selects SerpApi and saves its key without keeping the key in the form', async () => {
    const rows = (overrides: Partial<WebSearchProvider> = {}) => [
      provider('duckduckgo'),
      provider('firecrawl'),
      provider('serpapi', overrides),
    ]
    respond(config({ fetch_direct: true, fetch_ready: true, providers: rows() }))
    const selected = { provider: 'serpapi', fetch_direct: true, fetch_ready: true } as const
    update.mockResolvedValue(config({ ...selected, providers: rows() }))
    setKey.mockResolvedValue(
      config({
        ...selected,
        providers: rows({ has_api_key: true, ready: true, api_key_fingerprint: '...test' }),
      })
    )
    wrap(<WebSearchPanel />)
    expect(await screen.findByText(/SerpApi, Tavily or TinyFish instead/)).toBeInTheDocument()

    await userEvent.click(await screen.findByRole('combobox', { name: 'Search provider' }))
    await userEvent.click(screen.getByRole('option', { name: 'SerpApi (no key stored)' }))
    await userEvent.click(screen.getByRole('button', { name: /Save settings/ }))
    expect(
      await screen.findByText(
        'SerpApi is selected but no SerpApi key is stored, so link searches run on DuckDuckGo.'
      )
    ).toBeVisible()
    expect(update).toHaveBeenCalledWith({ provider: 'serpapi' })

    const key = screen.getByPlaceholderText('Paste the SerpApi key')
    await userEvent.type(key, 'fake-serpapi-key')
    const [saveKey] = screen
      .getAllByRole<HTMLButtonElement>('button', { name: 'Save key' })
      .filter((button) => !button.disabled)
    await userEvent.click(saveKey)

    expect(await screen.findByText('Link searches run on SerpApi.')).toBeVisible()
    expect(setKey).toHaveBeenCalledWith('serpapi', 'fake-serpapi-key')
    expect(key).toHaveValue('')
  })

  it('names who takes over before a key is removed', async () => {
    const stored = { has_api_key: true, ready: true }
    respond(config({ providers: [provider('duckduckgo'), provider('exa', stored)] }))
    wrap(<WebSearchPanel />)
    await userEvent.click(await screen.findByRole('button', { name: 'Remove key' }))
    const asked = await screen.findByRole('dialog')
    expect(asked).toHaveTextContent(
      'Without it: Link searches run on DuckDuckGo, which needs no key. The agent cannot open pages'
    )
    expect(asked).toHaveTextContent(
      'A written answer with its sources needs an Exa or Perplexity key.'
    )
  })

  it('shows a stored key as a fingerprint and never as a value', async () => {
    respond(
      config({
        providers: [
          provider('duckduckgo'),
          provider('tavily', {
            has_api_key: true,
            ready: true,
            api_key_fingerprint: '...6789 sha256:0123456789ab',
          }),
          provider('perplexity'),
        ],
      })
    )
    const { container } = wrap(<WebSearchPanel />)
    expect(await screen.findByText(/\.\.\.6789 sha256:0123456789ab/)).toBeInTheDocument()
    for (const input of container.querySelectorAll('input[type="password"]')) {
      expect((input as HTMLInputElement).value).toBe('')
    }
  })

  it('tests a typed key without saving it', async () => {
    testProvider.mockResolvedValue({
      ok: true,
      provider: 'tavily',
      message: 'Tavily answered with 3 results.',
      latency_ms: 420,
      result_count: 3,
      data: config(),
    })
    wrap(<WebSearchPanel />)
    // The rows by name: DuckDuckGo has a Test button and no key field.
    const fields = await screen.findAllByLabelText(/API key/)
    await userEvent.type(fields[3], 'tvly-typed-0123456789')
    const tests = screen.getAllByRole('button', { name: /^Test$/ })
    await userEvent.click(tests[4])
    expect(testProvider).toHaveBeenCalledWith('tavily', 'tvly-typed-0123456789')
    expect(setKey).not.toHaveBeenCalled()
    expect(await screen.findByText('Tavily answered with 3 results.')).toBeInTheDocument()
  })
})
