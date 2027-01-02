import { describe, expect, it } from 'vitest'
import cards from '../../../src-tauri/tests/fixtures/agent/routine_code_cards.json'
import {
  codeLines,
  durationLabel,
  easyToMiss,
  readScript,
  SCRIPT_INTERVALS,
  scriptShown,
} from './automationCode'

const CODE = cards.new.shown.code

describe('a script as the trader reads it', () => {
  it('keeps every line under its number, the empty ones too', () => {
    expect(codeLines('a\n\n  b\n')).toEqual([
      { number: 1, text: 'a' },
      { number: 2, text: '' },
      { number: 3, text: '  b' },
    ])
  })

  it('names a line that goes on over several rows, by blanks and by tabs as well', () => {
    const said = 'Line 2 is long and goes on over several rows. Read it to its end.'
    for (const filler of ['x'.repeat(121), ' '.repeat(121), '\t'.repeat(16)]) {
      expect(easyToMiss(codeLines(`a\n${filler}b`))).toEqual([said])
    }
    expect(easyToMiss(codeLines(`a\n${'x'.repeat(120)}`))).toEqual([])
  })

  it('names a wide gap with code below it', () => {
    expect(easyToMiss(codeLines(`a${'\n'.repeat(9)}b`))).toEqual([
      'Lines 2 to 9 are empty: the code goes on after them.',
    ])
    expect(easyToMiss(codeLines(`a${'\n'.repeat(8)}b`))).toEqual([])
    expect(easyToMiss(codeLines(`a${'\n'.repeat(20)}`))).toEqual([])
  })
})

describe('what the compiler says before a script may run', () => {
  it('lets one that compiles and can raise an alert pass', async () => {
    expect(await readScript(CODE, true)).toEqual({ faults: [], alerts: true })
  })

  it('names the line of what is wrong', async () => {
    const { faults } = await readScript('study("A")\nplot(nothing, "A")\n', false)
    expect(faults[0]).toMatch(/^Line 2: .*nothing/)
  })

  it('a check that can raise no alert could never wake the bot', async () => {
    const quiet = 'study("A")\nplot(close, "A")\n'
    expect((await readScript(quiet, true)).faults).toEqual([
      'It has no alert(), so it can never wake the bot. Add one where the bot is to look.',
    ])
    expect((await readScript(quiet, false)).faults).toEqual([])
  })
})

it('sends the symbol as the server stores it', () => {
  const chart = { symbol: ' infy ', exchange: 'NSE', interval: '5m' }
  expect(scriptShown('x', chart)).toEqual({ ...chart, code: 'x', symbol: 'INFY' })
})

it('offers the bars the language has a word for, which are the ones the server takes', () => {
  expect(SCRIPT_INTERVALS).toEqual('1m 2m 3m 5m 10m 15m 20m 30m 1h 2h 3h 4h D W M'.split(' '))
})

it('says how long a run took', () => {
  expect([40, 1234, 12_400].map(durationLabel)).toEqual(['0.0 s', '1.2 s', '12 s'])
})
