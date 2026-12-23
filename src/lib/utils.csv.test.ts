import { describe, expect, it } from 'vitest'
import { csvFileName } from './csvFileName'
import { sanitizeCSV } from './utils'

describe('sanitizeCSV', () => {
  it.each([
    [-1250.5, '-1250.5'],
    [-65, '-65'],
    [0, '0'],
    ['-1250.5', '-1250.5'],
    ['-65', '-65'],
  ])('writes the number %j as a number', (value, cell) => {
    expect(sanitizeCSV(value)).toBe(cell)
  })

  it.each([
    ['-1+cmd', "'-1+cmd"],
    ["-1+cmd|' /C calc'!A0", "'-1+cmd|' /C calc'!A0"],
    ['-2-3', "'-2-3"],
    ['-1.5.2', "'-1.5.2"],
    ['-65\n=1', '"\'-65\n=1"'],
    ['-', "'-"],
    ['+91', "'+91"],
    ['=1+1', "'=1+1"],
    ['@SUM(A1)', "'@SUM(A1)"],
    ['\t=1+1', "'\t=1+1"],
  ])('guards the text %j', (value, cell) => {
    expect(sanitizeCSV(value)).toBe(cell)
  })

  // Left bare, the part after the comma was a cell of its own with no guard.
  it('keeps guarded text with a comma or a quote in one cell', () => {
    expect(sanitizeCSV('=1,=2+cmd')).toBe('"\'=1,=2+cmd"')
    expect(sanitizeCSV('=HYPERLINK("http://x","y")')).toBe('"\'=HYPERLINK(""http://x"",""y"")"')
  })

  it('leaves a missing value, and a figure that is no number, empty', () => {
    expect([null, undefined, Number.NaN, Number.NEGATIVE_INFINITY].map(sanitizeCSV)).toEqual([
      '',
      '',
      '',
      '',
    ])
  })
})

describe('csvFileName', () => {
  it('takes the day in India', () => {
    // 04:00 IST on 23 December is still the 22nd in UTC.
    expect(csvFileName('tradebook', Date.parse('2026-12-22T22:30:00Z'))).toBe(
      'tradebook_2026-12-23.csv'
    )
  })
})
