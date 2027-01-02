import { describe, expect, it } from 'vitest'
import { forgottenLine, isTooManyTicked, takeNames } from './transfer'

describe('takeNames', () => {
  it('names the fields a merge may take from the file', () => {
    expect(takeNames(['description', 'instructions'])).toBe('job and instructions')
    expect(takeNames(['instructions'])).toBe('instructions')
  })
})

describe('forgottenLine', () => {
  const line = (skills: number, automations: number) =>
    forgottenLine({ forgotten_in_skills: skills, forgotten_in_automations: automations })

  it('counts the skills and automations that go whole', () => {
    expect(forgottenLine(undefined)).toBeNull()
    expect(line(0, 0)).toBeNull()
    expect(line(0, 1)).toBe(
      '1 automation still mentions something you asked the bot to forget. Automations go into the file whole, so edit it first if that should stay here.'
    )
    expect(line(2, 1)).toBe(
      '2 learned skills and 1 automation still mention something you asked the bot to forget. Skills and automations go into the file whole, so edit them first if that should stay here.'
    )
  })
})

describe('isTooManyTicked', () => {
  const ticked = (note: string) => isTooManyTicked({ notes: { 'bot-1': [note] } })

  it('takes what fits in the address of a request', () => {
    expect(isTooManyTicked({})).toBe(false)
    expect(ticked('a'.repeat(29_900))).toBe(false)
    expect(ticked('a'.repeat(30_001))).toBe(true)
    expect(ticked('न'.repeat(6_600))).toBe(false)
    expect(ticked('न'.repeat(6_700))).toBe(true)
  })
})
