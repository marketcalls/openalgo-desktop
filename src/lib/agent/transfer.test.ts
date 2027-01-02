import { describe, expect, it } from 'vitest'
import { isTooManyTicked, takeNames } from './transfer'

describe('takeNames', () => {
  it('names the fields a merge may take from the file', () => {
    expect(takeNames(['description', 'instructions'])).toBe('job and instructions')
    expect(takeNames(['instructions'])).toBe('instructions')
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
