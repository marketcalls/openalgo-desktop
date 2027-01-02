import AxeBuilder from '@axe-core/playwright'
import { expect, type Locator, type Page, test } from '@playwright/test'
import { OPEN_CHAT, stubAgent } from './support/agentAnswers'

/**
 * Where things stand on the Agent page. Below 768 pixels the list of chats is
 * above the chat and not beside it, and the model's menu is in the message box
 * and not in the header (web openalgo#2864). None of that is visible to jsdom.
 */

type Look = 'light' | 'dark'

async function open(page: Page, width: number, look: Look = 'light', height = 812) {
  await page.addInitScript(
    (state) => localStorage.setItem('openalgo-theme', JSON.stringify({ state, version: 1 })),
    { mode: look, color: 'magenta', appMode: 'live', nav: 'rail' }
  )
  await page.route('**/auth/session-status', (route) =>
    route.fulfill({
      status: 200,
      json: {
        status: 'success',
        logged_in: true,
        authenticated: true,
        broker: 'angel',
        username: 'e2e',
        active_sessions: 1,
      },
    })
  )
  await stubAgent(page)
  await page.setViewportSize({ width, height })
  await page.goto(`/agent/c/${OPEN_CHAT}`)
  await expect(page.getByText(/^Level 12 stands/)).toBeAttached()
  await expect(modelMenu(page)).toHaveCount(1)
}

const list = (page: Page) => page.getByRole('complementary', { name: 'Conversations' })
const header = (page: Page) => page.locator('[data-agent-ui] header')
const box = (page: Page) => page.getByRole('textbox', { name: 'Message the agent' })
const showChats = (page: Page) => page.getByRole('button', { name: 'Show conversations' })
const modelMenu = (page: Page) => page.getByRole('button', { name: /^Model Luna/ })

/** Where something stands, which fails the test when it stands nowhere. */
async function place(of: Locator) {
  await expect(of).toBeVisible()
  const at = await of.boundingBox()
  if (at === null) throw new Error('not on the page')
  return { ...at, right: at.x + at.width, bottom: at.y + at.height }
}

const overflow = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)

async function expectAccessible(page: Page) {
  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' | ')}`)).toEqual([])
}

for (const width of [375, 767]) {
  test.describe(`The Agent page ${width} pixels wide`, () => {
    test('has the chats above the chat, at most 45% high, and a message box in view', async ({
      page,
    }) => {
      await open(page, width)
      await showChats(page).click()
      const chats = await place(list(page))
      const top = await place(header(page))
      const pane = await place(page.locator('[data-agent-ui]'))

      expect(chats.width).toBeCloseTo(width, 0)
      expect(chats.height).toBeLessThanOrEqual(pane.height * 0.45 + 1)
      expect(top.y).toBeGreaterThanOrEqual(chats.bottom - 1)
      expect(top.width).toBeCloseTo(width, 0)
      await expect(box(page)).toBeInViewport({ ratio: 1 })
      expect(await overflow(page)).toBeLessThanOrEqual(0)
    })

    test('folds the chats into two icons over the header, which keeps them room', async ({
      page,
    }) => {
      await open(page, width)
      await expect(list(page), 'folded until the trader opens it').toHaveCount(0)
      await showChats(page).click()
      await page.getByRole('button', { name: 'Hide conversations' }).click()
      await expect(list(page)).toHaveCount(0)

      const top = await place(header(page))
      const pane = page.locator('[data-agent-ui]')
      const icons = [
        await place(showChats(page)),
        await place(pane.getByRole('link', { name: /^Inbox/ }).or(pane.getByRole('button', { name: /^Inbox/ }))),
      ]
      const about = await place(page.getByRole('button', { name: 'About OpenAlgo' }))
      for (const icon of icons) {
        expect(icon.y).toBeGreaterThanOrEqual(top.y - 1)
        expect(icon.bottom).toBeLessThanOrEqual(top.bottom + 1)
        expect(icon.right).toBeLessThanOrEqual(about.x + 1)
        expect(Math.min(icon.width, icon.height)).toBeGreaterThanOrEqual(44)
      }
      for (const hidden of [/^Search chats$/, /^Automations$/, /^New chat$/]) {
        await expect(pane.getByRole('link', { name: hidden })).toHaveCount(0)
        await expect(pane.getByRole('button', { name: hidden })).toHaveCount(0)
      }
      expect(await overflow(page)).toBeLessThanOrEqual(0)
    })

    test("has the model's menu in the message box", async ({ page }) => {
      await open(page, width)
      const menu = await place(modelMenu(page))
      expect(menu.y).toBeGreaterThan((await place(box(page))).y)
    })
  })
}

test.describe('The Agent page from 768 pixels', () => {
  for (const width of [768, 1440]) {
    test(`has the chats beside the chat and the model's menu in the header at ${width}`, async ({
      page,
    }) => {
      await open(page, width)
      const chats = await place(list(page))
      const top = await place(header(page))
      const menu = await place(modelMenu(page))

      expect(top.x).toBeGreaterThanOrEqual(chats.right - 1)
      expect(top.y).toBeLessThan(chats.bottom)
      expect(menu.y).toBeGreaterThanOrEqual(top.y)
      expect(menu.bottom).toBeLessThanOrEqual(top.bottom)
      await expect(box(page)).toBeInViewport({ ratio: 1 })
      expect(await overflow(page)).toBeLessThanOrEqual(0)
    })
  }

  test('keeps the answers and the message box in one column of 55rem', async ({ page }) => {
    await open(page, 1680)
    const columns = page.locator('[data-agent-ui] .max-w-\\[55rem\\]')
    await expect(columns).toHaveCount(2)
    const [answers, message] = [await place(columns.nth(0)), await place(columns.nth(1))]
    expect([answers.width, message.width]).toEqual([880, 880])
  })
})

for (const look of ['light', 'dark'] as const) {
  for (const width of [375, 1280]) {
    test(`The Agent page has no accessibility findings (${look}, ${width})`, async ({ page }) => {
      await open(page, width, look)
      await expectAccessible(page)
      if (width < 768) {
        await showChats(page).click()
        await expect(list(page)).toBeVisible()
        await expectAccessible(page)
      }
    })
  }
}
