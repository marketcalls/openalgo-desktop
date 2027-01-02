import { renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import type { Bot } from '@/api/agent'
import { ownBot } from '@/test/botFixtures'
import { offersSetup } from './setup'
import { useBotSetup } from './useBotSetup'

function bot(values: Partial<Bot> = {}): Bot {
  return ownBot(8, { description: null, instructions: null, ...values })
}

describe('offersSetup', () => {
  it('offers setup to a bot with no description and no instructions', () => {
    expect(offersSetup(bot())).toBe(true)
    expect(offersSetup(bot({ description: '  ', instructions: '' }))).toBe(true)
  })

  it('offers nothing to a bot already set up, or to the built-in bot', () => {
    expect(offersSetup(bot({ description: 'Options desk' }))).toBe(false)
    expect(offersSetup(bot({ instructions: 'Trade NIFTY.' }))).toBe(false)
    expect(offersSetup(null)).toBe(false)
  })

  // The web needs the memory tools here, which write the bot's profile there.
  it('offers setup whatever tools the bot has, which only proposes its profile', () => {
    expect(offersSetup(bot({ toolkits: ['market'] }))).toBe(true)
    expect(offersSetup(bot({ toolkits: [] }))).toBe(true)
  })
})

describe('useBotSetup', () => {
  it('offers setup in a new chat only, not in one the bot has answered in', () => {
    const fresh = bot()
    const { result, rerender } = renderHook((newChat: boolean) => useBotSetup(fresh, newChat), {
      initialProps: true,
    })
    expect(result.current.offered).toBe(true)
    rerender(false)
    expect(result.current.offered).toBe(false)
  })
})
