import { readFileSync } from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'
import cards from './fixtures/stored-cards.json'
import {
  callIn,
  canPlot,
  isStoredCard,
  STORED_COMPONENTS,
  saidIn,
  saysFigures,
  statementsOf,
  storedChart,
  storedPrograms,
} from './storedCards'

const GUIDE = readFileSync(path.resolve(__dirname, 'fixtures/openui-lang-1.0.md'), 'utf-8')

/** The components the earlier versions taught, with their arguments in order. */
function taught(): Record<string, string[]> {
  const section = GUIDE.split('## Component Signatures')[1].split('\n## ')[0]
  const found: Record<string, string[]> = {}
  for (const line of section.split('\n')) {
    const match = /^([A-Z]\w*)\((.*)\) - /.exec(line)
    if (!match) continue
    // Only a name at the top level of the signature is an argument.
    const flat = match[2].replace(/\([^()]*\)/g, '')
    found[match[1]] = flat.split(', ').map((part) => part.split(/\??:/)[0].trim())
  }
  return found
}

describe('the cards stored by 1.0.4 to 1.0.16', () => {
  it('knows every component those versions taught, with its arguments in order', () => {
    const guide = taught()
    expect(Object.keys(guide)).toHaveLength(22)
    expect(STORED_COMPONENTS).toEqual(guide)
  })

  it('has a stored card of every component', () => {
    const all = cards.map((card) => card.markup).join('\n')
    const without = Object.keys(STORED_COMPONENTS).filter(
      (name) => !new RegExp(`\\b${name}\\(`).test(all)
    )
    expect(without).toEqual([])
  })

  it('reads every one of them as a stored card, and no view of this version', () => {
    for (const card of cards) expect(isStoredCard(card.markup), card.name).toBe(true)
    expect(isStoredCard('root = Col([t])\nt = Title("Root = Card(")')).toBe(false)
    expect(isStoredCard('$tf = "5m"\nroot = Dashboard([])')).toBe(false)
    expect(isStoredCard('t = Text("root = Col(")\nroot = Card([t])')).toBe(true)
    expect(isStoredCard('nothing to read')).toBe(true)
  })

  it('splits two cards stored end to end, and no string that looks like one', () => {
    const first = 'root = Card([n])\nn = TextContent("say root = Card( here")'
    const second = 'root = Card([])'
    expect(storedPrograms(first + second)).toEqual([first, second])
    expect(storedPrograms(`$open = true\n${first}`)).toEqual([`$open = true\n${first}`])
    expect(storedPrograms('root = Card([root2])\nroot2 = Tag("x")')).toHaveLength(1)
  })

  it('says what a part says, without the words that set its look', () => {
    expect(saidIn('Callout("warning", "Margin \\"low\\"", "Only 12% left", $open)')).toEqual([
      'Margin "low"',
      'Only 12% left',
    ])
    expect(saidIn('BarChart(["A1"], [Series("Qty", [65, -10.5, null])], "stacked")')).toEqual([
      'A1',
      'Qty',
      '65',
      '-10.5',
    ])
    expect(saidIn('TextContent("cut sho')).toEqual(['cut sho'])
  })

  it('finds a statement and a call inside it', () => {
    const program = 'root = Card([a,\n b])\na = Tag("x = y")\nb = Odd("(", [1])'
    expect([...statementsOf(program).keys()]).toEqual(['root', 'a', 'b'])
    expect(statementsOf(program).get('root')).toBe('Card([a,\n b])')
    expect(callIn('Card([Tag("a"), Odd("(", [1]), Tag("b")])', 'Odd')).toBe('Odd("(", [1])')
  })

  it('leaves a figure a chart lacks out, never as zero', () => {
    const chart = storedChart('BarChart', {
      labels: ['A', 'B', 'C', 'D'],
      series: [
        { typeName: 'Series', props: { category: 'Open interest', values: [5, null, '7.5'] } },
      ],
    })
    expect(chart.series).toEqual([{ name: 'Open interest', values: [5, null, 7.5, null] }])
    expect(canPlot(chart)).toBe(true)
  })

  it('plots no chart without figures, and no pie with a part missing or below zero', () => {
    const pie = (values: unknown[]) =>
      canPlot(storedChart('PieChart', { labels: ['A', 'B'], values }))
    expect(pie([60, 40])).toBe(true)
    expect(pie([60])).toBe(false)
    expect(pie([60, -40])).toBe(false)
    expect(canPlot(storedChart('LineChart', { labels: [], series: [] }))).toBe(false)
  })

  it('tells a card with figures from one of words, dates and contracts', () => {
    expect(saysFigures('Col("Qty", [65])')).toBe(true)
    expect(saysFigures('TextContent("Cash is Rs 1,25,000.50")')).toBe(true)
    expect(saysFigures('TextContent("NIFTY30DEC2624000CE expires 30-DEC-26 at 15:30")')).toBe(false)
  })
})
