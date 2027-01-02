import type { Page } from '@playwright/test'
import { builtinBot, ownBot } from '../../src/test/botFixtures'
import { modelRow } from '../../src/test/modelFixtures'

/**
 * Server answers for the Agent page: two bots, a list of chats longer than a
 * phone is high, and a chat with a question and a long answer.
 */

const CHATS = 24
/** The chat the page is opened on. */
export const OPEN_CHAT = 7
const AT = '2026-12-31T04:10:00+00:00'

/** A chat of the built-in bot's as the server lists it. */
export const chat = (id: number) => ({
  id,
  user_id: 'e2e',
  title: `Levels of the week ${id}`,
  surface: 'chat',
  agno_session_id: null,
  bot_id: null,
  model_id: null,
  kind: null,
  routine_id: null,
  running: false,
  queued: 0,
  created_at: AT,
  updated_at: AT,
})

export const message = (id: number, role: string, content: string) => ({
  id,
  conversation_id: OPEN_CHAT,
  role,
  content,
  tools: [],
  notices: [],
  sent_mid_turn: false,
  origin: null,
  created_at: AT,
})

const ANSWER = Array.from(
  { length: 12 },
  (_, i) =>
    `Level ${i + 1} stands where the last three sessions turned, and the day closed above it twice.`
).join('\n\n')

const answers = (): Record<string, unknown> => ({
  status: { configured: true, default_model_id: 1, model_count: 1 },
  settings: { data: { trading_enabled: false } },
  models: { data: [modelRow({ id: 1, display_name: 'Luna', is_default: true })] },
  'model-catalog': { data: [] },
  bots: { data: [ownBot(3, { name: 'Options desk' })], builtin: builtinBot(), toolkits: [] },
  inbox: { data: { rows: [], count: 0 } },
  voice: { data: {} },
  'conversations?*': { data: Array.from({ length: CHATS }, (_, i) => chat(i + 1)) },
  [`conversations/${OPEN_CHAT}`]: {
    data: chat(OPEN_CHAT),
    messages: [
      message(1, 'user', 'Where are the levels of NIFTY this week?'),
      message(2, 'assistant', ANSWER),
    ],
    open_requests: [],
  },
  [`conversations/${OPEN_CHAT}/queue`]: { data: [] },
  [`conversations/${OPEN_CHAT}/check-backs`]: { data: [] },
  [`conversations/${OPEN_CHAT}/watches`]: { data: [] },
})

export async function stubAgent(page: Page, more: Record<string, unknown> = {}) {
  // The preview answers a path it does not know with the page itself.
  await page.route('**/agent/api/**', (route) => route.fulfill({ status: 503, json: {} }))
  for (const [path, body] of Object.entries({ ...answers(), ...more })) {
    await page.route(`**/agent/api/${path}`, (route) => route.fulfill({ status: 200, json: body }))
  }
}
