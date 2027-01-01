import type { AgentModel } from '@/api/agent'

/** A model of the trader's: OpenAI's, switched on, tested, on the shared key. */
export function modelRow(overrides: Partial<AgentModel> = {}): AgentModel {
  return {
    id: 1,
    provider_kind: 'openai',
    model_name: 'gpt-6.1-sol',
    display_name: 'GPT-6.1 Sol',
    base_url: null,
    enabled: true,
    is_default: false,
    supports_reasoning: false,
    default_reasoning_effort: 'off',
    supports_vision: false,
    tools_unreliable: false,
    last_tested_at: '2026-12-04T09:00:00+00:00',
    last_test_ok: true,
    last_test_error: null,
    has_api_key: true,
    api_key_fingerprint: '...wxyz sha256:0123456789ab',
    api_key_source: 'provider:openai',
    created_at: '2026-12-04T09:00:00+00:00',
    updated_at: '2026-12-04T09:00:00+00:00',
    ...overrides,
  }
}
