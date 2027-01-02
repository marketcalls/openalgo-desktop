/** The web's `settingsStatus.test.ts`, less engines and chat apps, plus the desktop's own rows. */

import { describe, expect, it } from 'vitest'
import type {
  AgentModel,
  AgentSettings,
  ChatGptStatus,
  VoiceConfig,
  WebSearchConfig,
} from '@/api/agent'
import {
  chatGptStatus,
  instructionsStatus,
  limitsStatus,
  modelsStatus,
  tradingStatus,
  voiceStatus,
  webSearchStatus,
} from './settingsStatus'

function model(overrides: Partial<AgentModel>): AgentModel {
  return { display_name: 'GPT', enabled: true, is_default: false, ...overrides } as AgentModel
}

function settings(overrides: Partial<AgentSettings>): AgentSettings {
  return {
    max_orders_per_session: 20,
    max_order_value: '500000.00',
    require_analyzer_mode: false,
    system_prompt: null,
    ...overrides,
  } as AgentSettings
}

function search(
  chosen: string,
  keys: string[],
  fetchReady = false,
  answer = false
): WebSearchConfig {
  return {
    provider: chosen,
    fetch_provider: 'firecrawl',
    fetch_ready: fetchReady,
    providers: ['duckduckgo', 'exa', 'tavily', 'perplexity'].map((id) => ({
      id,
      label: id === 'duckduckgo' ? 'DuckDuckGo' : id[0].toUpperCase() + id.slice(1),
      needs_key: id !== 'duckduckgo',
      result_kind: answer && id === 'perplexity' ? 'answer' : 'links',
      ready: id === 'duckduckgo' || keys.includes(id),
    })),
  } as WebSearchConfig
}

describe('modelsStatus', () => {
  it('names how many and which one answers by default', () => {
    expect(modelsStatus(undefined).status.text).toBe('Checking')
    expect(modelsStatus([])).toEqual({ status: { tone: null, text: 'None yet' }, action: 'Set up' })
    expect(modelsStatus([model({})]).status).toEqual({ tone: 'ready', text: '1 model' })
    expect(
      modelsStatus([model({}), model({ is_default: true, display_name: 'Claude' })]).status
    ).toEqual({ tone: 'ready', text: '2 models · Claude by default' })
    expect(modelsStatus([model({ enabled: false })]).status.tone).toBeNull()
  })
})

describe('tradingStatus', () => {
  it('says where an approved order goes, and only when it is known', () => {
    expect(tradingStatus(false, false)).toEqual({ tone: null, text: 'Off' })
    expect(tradingStatus(true, false)).toEqual({
      tone: 'attention',
      text: 'On · Live: approved orders reach your broker',
    })
    expect(tradingStatus(true, true)).toEqual({
      tone: 'ready',
      text: 'On · Analyzer mode: orders stay in the sandbox',
    })
    expect(tradingStatus(true, null)).toEqual({ tone: 'ready', text: 'On' })
  })
})

describe('limitsStatus', () => {
  it('shows the two limits a trader looks for, in rupees', () => {
    expect(limitsStatus(undefined).text).toBe('Checking')
    expect(limitsStatus(settings({})).text).toBe('Up to 20 orders a chat, ₹5,00,000 each')
    expect(
      limitsStatus(settings({ max_orders_per_session: 1, max_order_value: '1250.50' })).text
    ).toBe('Up to 1 order a chat, ₹1,250.50 each')
  })

  it('says when the limits stop every order or every live order', () => {
    expect(limitsStatus(settings({ max_orders_per_session: 0 }))).toEqual({
      tone: 'attention',
      text: 'No orders: the limit for one chat is 0',
    })
    expect(limitsStatus(settings({ require_analyzer_mode: true })).text).toMatch(
      /· Only in analyzer mode$/
    )
  })
})

describe('instructionsStatus', () => {
  it('says whose instructions the agent works from', () => {
    expect(instructionsStatus(undefined).text).toBe('Checking')
    expect(instructionsStatus(settings({ system_prompt: '  ' })).text).toBe('Built-in instructions')
    expect(instructionsStatus(settings({ system_prompt: 'a'.repeat(1234) }))).toEqual({
      tone: 'ready',
      text: 'Your own, 1,234 characters',
    })
  })
})

describe('voiceStatus', () => {
  it('says what voice still needs', () => {
    const config = (enabled: boolean, key: boolean) =>
      ({ voice_enabled: enabled, key: { has_value: key } }) as VoiceConfig
    expect(voiceStatus(undefined).status.text).toBe('Checking')
    expect(voiceStatus(config(false, true)).status.text).toBe('Off')
    expect(voiceStatus(config(true, false)).status).toEqual({
      tone: 'attention',
      text: 'Needs an OpenAI key',
    })
    expect(voiceStatus(config(true, true))).toEqual({
      status: { tone: 'ready', text: 'On' },
      action: 'Manage',
    })
  })
})

describe('webSearchStatus', () => {
  it('names who searches: a chosen DuckDuckGo stays first whatever keys are stored', () => {
    expect(webSearchStatus(undefined).text).toBe('Checking')
    expect(webSearchStatus(search('duckduckgo', [])).text).toBe('DuckDuckGo')
    expect(webSearchStatus(search('duckduckgo', ['exa'], true)).text).toBe(
      'DuckDuckGo · Reads whole pages'
    )
    expect(webSearchStatus(search('exa', ['exa', 'tavily'])).text).toBe('Exa')
    expect(webSearchStatus(search('exa', ['tavily'])).text).toBe('Tavily')
    expect(webSearchStatus(search('perplexity', ['perplexity'], false, true)).text).toBe(
      'Perplexity'
    )
  })
})

describe('chatGptStatus', () => {
  it('names the account once signed in, and says so while a sign-in runs', () => {
    const signedIn = { email: 'trader@example.com' } as ChatGptStatus
    expect(chatGptStatus('signed_in', signedIn)).toEqual({
      status: { tone: 'ready', text: 'Signed in · trader@example.com' },
      action: 'Manage',
    })
    expect(chatGptStatus('signed_in', { email: null } as ChatGptStatus).status.text).toBe(
      'Signed in'
    )
    expect(chatGptStatus('waiting', undefined).status.text).toBe('Signing in…')
  })

  it.each(['signed_out', 'transfer'] as const)('offers to set it up when %s', (state) => {
    expect(chatGptStatus(state, undefined)).toEqual({
      status: { tone: null, text: 'Not signed in' },
      action: 'Set up',
    })
  })
})
