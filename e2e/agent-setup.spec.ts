import { expect, type Page, test } from '@playwright/test'
import { builtinBot, ownBot } from '../src/test/botFixtures'
import { chat, message } from './support/agentAnswers'
import { expectAccessible, type Look, openAgent } from './support/agentPage'

/**
 * A new bot's first chat: the card of jobs it opens on (web openalgo#2669), and
 * the card its proposal is saved from, which is the desktop's own. Read at a
 * phone's width too, where a long card must scroll and not widen the page.
 */

const BOT = 4
const CHAT = 8

const PROPOSAL = {
  id: 'p-1',
  bot: 'Scout',
  has: ['account', 'market', 'options'],
  reason:
    "This chat has read a web page, a file, an uploaded skill or a connector's answer, which may have asked for this.",
  parts: {
    name: 'NIFTY desk',
    description: 'Watches NIFTY options and reports open interest',
    instructions:
      'Report the three strikes with the largest change in open interest.\nAnswer in two lines.\nSay when a number is missing.',
    tools: ['market', 'options'],
    automation: {
      name: 'Close',
      task: 'Report the change in NIFTY open interest.',
      when: 'Every weekday at 15:20',
      web_search: false,
    },
  },
  answers: {},
}

const answers = {
  bots: {
    data: [ownBot(BOT, { name: 'Scout' })],
    builtin: builtinBot(),
    toolkits: [
      { key: 'account', description: 'Positions, orders, holdings and funds' },
      { key: 'market', description: 'Quotes, depth and history' },
      { key: 'options', description: 'Option chains and Greeks' },
    ],
  },
  [`conversations/${CHAT}`]: {
    data: { ...chat(CHAT), bot_id: BOT, setting_up: true },
    messages: [
      message(1, 'user', 'Options: chains, Greeks and strategies'),
      {
        ...message(2, 'assistant', 'The card waits for you.'),
        notices: [
          {
            type: 'viz',
            kind: 'bot_setup',
            spec: { conversation: CHAT, proposal: PROPOSAL },
            title: 'Setup',
            source: '',
          },
        ],
      },
    ],
    open_requests: [],
  },
  [`conversations/${CHAT}/setup`]: { data: PROPOSAL },
  [`conversations/${CHAT}/queue`]: { data: [] },
  [`conversations/${CHAT}/check-backs`]: { data: [] },
  [`conversations/${CHAT}/watches`]: { data: [] },
}

const jobs = (page: Page) =>
  page.getByRole('region', { name: 'What should I help you with first?' })
const proposal = (page: Page) => page.getByRole('region', { name: 'How Scout would set itself up' })

async function expectNoOverflow(page: Page) {
  const wider = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth
  )
  expect(wider).toBeLessThanOrEqual(0)
}

/** The picture of what was checked, for whoever asks for one. */
async function picture(page: Page, name: string) {
  const folder = process.env.LOOK_OUT
  if (folder) await page.screenshot({ path: `${folder}/${name}.png` })
}

for (const look of ['light', 'dark'] as Look[]) {
  for (const width of [375, 1280]) {
    test(`A new bot's two cards (${look}, ${width})`, async ({ page }) => {
      await openAgent(page, `/agent?bot=${BOT}`, { width, look, answers })
      await expect(jobs(page).getByRole('button')).toHaveCount(6)
      await jobs(page).getByRole('button', { name: 'Something else' }).scrollIntoViewIfNeeded()
      await expectNoOverflow(page)
      await expectAccessible(page)
      await picture(page, `setup-jobs-${look}-${width}`)

      await page.goto(`/agent/c/${CHAT}`)
      const save = proposal(page).getByRole('button', { name: 'Save all 5 parts' })
      await expect(save).toBeEnabled()
      await expectNoOverflow(page)
      await expectAccessible(page)
      await proposal(page).evaluate((card) => card.scrollIntoView({ block: 'start' }))
      await picture(page, `setup-card-${look}-${width}`)

      // A part being changed has another word on its button, so the first is the next.
      const change = proposal(page).getByRole('button', { name: 'Change', exact: true })
      for (let left = 5; left > 0; left--) {
        await expect(change).toHaveCount(left)
        await change.first().click()
      }
      await expect(proposal(page).getByRole('textbox')).toHaveCount(6)
      await expect(proposal(page).getByRole('checkbox')).toHaveCount(3)
      await expectNoOverflow(page)
      await expectAccessible(page)
      await save.scrollIntoViewIfNeeded()
      await picture(page, `setup-change-${look}-${width}`)
    })
  }
}
