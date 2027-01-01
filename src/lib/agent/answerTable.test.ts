import { describe, expect, it } from 'vitest'
import {
  answerLinks,
  type ColumnKind,
  cellTone,
  columnKinds,
  inertCell,
  isBlank,
  parseFigure,
  tableCsv,
  tableLinks,
  tableTsv,
} from './answerTable'

describe('parseFigure', () => {
  it.each([
    ['3,071.20', 3071.2],
    ['12,34,567.50', 1234567.5],
    ['-0.40%', -0.4],
    ['+1.69%', 1.69],
    ['₹ 19,23,456 Cr', 1923456],
    ['Rs. 450', 450],
    ['1.38x', 1.38],
    ['(1,250)', -1250],
    ['-2.42 pts', -2.42],
    ['\u22125.10', -5.1],
    ['+ ₹ 1,200', 1200],
    ['.5', 0.5],
  ])('reads %s as %s', (text, value) => {
    expect(parseFigure(text)).toBe(value)
  })

  it.each(['RELIANCE', 'NSE', 'Q3 FY26', '12 Dec 2026', 'Buy 50', '1,2,3 and 4', ''])(
    'reads %s as no figure',
    (text) => {
      expect(parseFigure(text)).toBeNull()
    }
  )
})

/** The fields a spreadsheet reads from `text`: a quote counts only where a field begins. */
function readBack(text: string, separator: string): string[] {
  const fields: string[] = []
  let field = ''
  let begins = true
  let quoted = false
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at]
    if (quoted) {
      if (char !== '"') field += char
      else if (text[at + 1] === '"') {
        field += char
        at += 1
      } else quoted = false
    } else if (char === separator || char === '\n' || char === '\r') {
      fields.push(field)
      field = ''
      begins = true
      continue
    } else if (char === '"' && begins) quoted = true
    else field += char
    begins = false
  }
  return [...fields, field]
}

/** Milliseconds `work` takes. */
function timeOf(work: () => void): number {
  const from = performance.now()
  work()
  return performance.now() - from
}

describe('text from a web page', () => {
  // Each took seconds to minutes, on every render of the answer. The short
  // one goes first: a pattern that is slow again fails on it and ends.
  it('is read at once, however many spaces a cell holds', () => {
    for (const spaces of [250, 20_000]) {
      for (const cell of [
        `(${' '.repeat(spaces)}x`,
        `1${' '.repeat(spaces)}x`,
        `-${' '.repeat(spaces)}x`,
      ]) {
        expect(timeOf(() => parseFigure(cell))).toBeLessThan(200)
        expect(timeOf(() => inertCell(cell))).toBeLessThan(200)
      }
    }
  })

  it('is searched for links at once, however many brackets it holds', () => {
    for (const piece of ['[', '[](http://', '[a](http://b', '<http://.']) {
      const text = piece.repeat(Math.ceil(20_000 / piece.length))
      expect(timeOf(() => answerLinks(text))).toBeLessThan(200)
      expect(timeOf(() => tableLinks(text, text.length - 10, text.length))).toBeLessThan(200)
    }
  })
})

describe('columnKinds', () => {
  const headers = ['Symbol', 'LTP', 'Change %', 'Volume', 'Sector']
  const rows = [
    ['RELIANCE', '3,071.20', '+1.20%', '45,12,300', 'Energy'],
    ['TCS', '4,120.00', '-0.40%', '12,00,450', 'IT'],
    ['INFY', '1,890.55', '0.00%', 'N/A', 'IT'],
  ]

  it('right-aligns figure columns, colours change columns and leaves text alone', () => {
    expect(columnKinds(headers, rows)).toEqual(['text', 'figure', 'change', 'figure', 'text'])
  })

  it('treats a column whose figures carry a plus as a change, whatever its header', () => {
    expect(
      columnKinds(
        ['Name', 'Since Dec'],
        [
          ['FIIs', '+1.10'],
          ['DIIs', '-2.42'],
        ]
      )
    ).toEqual(['text', 'change'])
  })

  it('keeps a plain column with negative figures uncoloured', () => {
    expect(
      columnKinds(
        ['Name', 'Net debt'],
        [
          ['A', '-200'],
          ['B', '340'],
        ]
      )
    ).toEqual(['text', 'figure'])
  })

  it('keeps a column of mostly words as text', () => {
    expect(columnKinds(['Note'], [['12'], ['strong buy'], ['hold']])).toEqual(['text'])
  })

  it('ignores blanks when deciding, and a column of only blanks is text', () => {
    expect(
      columnKinds(
        ['P&L', 'Empty'],
        [
          ['-', '-'],
          ['1,200', 'n/a'],
        ]
      )
    ).toEqual(['change', 'text'])
    expect(isBlank('N/A')).toBe(true)
  })

  it('keeps a stop loss or a maximum loss a plain figure, though its header says loss', () => {
    expect(
      columnKinds(
        ['Stop loss', 'SL', 'Max loss', 'Max profit', 'Loss'],
        [
          ['2,410.00', '2,410.00', '4,500', '+6,000', '-1,200'],
          ['3,050.50', '3,050.50', '12,000', '+9,500', '+300'],
        ]
      )
    ).toEqual(['figure', 'figure', 'figure', 'figure', 'change'])
  })
})

describe('cellTone', () => {
  it('colours a change by its sign, and nothing else', () => {
    expect(cellTone('change', '+1.20%')).toBe('up')
    expect(cellTone('change', '-0.40%')).toBe('down')
    expect(cellTone('change', '(1,250)')).toBe('down')
    expect(cellTone('change', '0.00%')).toBe('flat')
    expect(cellTone('change', 'n/a')).toBeNull()
    expect(cellTone('figure', '-200')).toBeNull()
    expect(cellTone('text', '+5')).toBeNull()
  })
})

describe('exports', () => {
  const model = {
    headers: ['Company', 'Market cap', 'Note'],
    rows: [
      ['Reliance', '₹ 19,23,456 Cr', 'Largest, by far'],
      ['Bharti "Airtel"', '₹ 9,12,000 Cr', 'line\nbreak'],
    ],
    kinds: ['text', 'figure', 'text'] as const,
    columnOf: new Map(),
  }

  it('writes CSV with every cell as written, quoting what needs it', () => {
    expect(tableCsv({ ...model, kinds: [...model.kinds] })).toBe(
      [
        'Company,Market cap,Note',
        'Reliance,"₹ 19,23,456 Cr","Largest, by far"',
        '"Bharti ""Airtel""","₹ 9,12,000 Cr","line\nbreak"',
      ].join('\r\n')
    )
  })

  it('opens a cell a spreadsheet would run as a formula as text, and keeps every figure', () => {
    const formulas = {
      headers: ['Name', 'Change'],
      rows: [
        ['=HYPERLINK("http://x.test","Click")', '-0.40%'],
        ['@SUM(A1:A2)', '+1,240.50'],
        ["-2+3+cmd|' /C calc'!A0", '-₹380.00'],
        ['+A1', '(1,250)'],
        ['-', '+5'],
      ],
      kinds: ['text', 'change'] as ColumnKind[],
      columnOf: new Map(),
    }
    const lines = tableCsv(formulas).split('\r\n')
    expect(lines[1]).toBe('"\'=HYPERLINK(""http://x.test"",""Click"")",-0.40%')
    expect(lines[2]).toBe('\'@SUM(A1:A2),"+1,240.50"')
    expect(lines[3]).toBe("'-2+3+cmd|' /C calc'!A0,-₹380.00")
    expect(lines[4]).toBe('\'+A1,"(1,250)"')
    expect(lines[5]).toBe('-,+5')
    expect(tableTsv(formulas).split('\r\n')[2]).toBe("'@SUM(A1:A2)\t+1,240.50")
    expect(inertCell('-2.42 pts')).toBe('-2.42 pts')
    expect(inertCell('Reliance')).toBe('Reliance')
  })

  it('opens a formula behind leading spaces, tabs or line breaks as text too', () => {
    for (const cell of [' =1', '  -2+3+cmd', ' +A1']) {
      expect(inertCell(cell)).toBe(`'${cell}`)
    }
    expect(['\t=1', '\r=1', '\n@SUM(A1)'].map(inertCell)).toEqual(["\t'=1", "\r'=1", "\n'@SUM(A1)"])
    for (const cell of ['\uff1dSUM(A1)', '\uff0b1+cmd', '\uff0d1+cmd', '\uff20SUM(A1)']) {
      expect(inertCell(cell)).toBe(`'${cell}`)
    }
    expect(inertCell(' -0.40%')).toBe(' -0.40%')
    expect(inertCell('\t+1,240.50')).toBe('\t+1,240.50')
  })

  it('opens a formula with its own quotes, or behind a separator, as text', () => {
    expect(inertCell('"=1+1"')).toBe(`'"=1+1"`)
    expect(inertCell('a;=1+1;b')).toBe("a;'=1+1;b")
    expect(inertCell('a, "@SUM(A1)"')).toBe(`a,' "@SUM(A1)"`)
    expect(inertCell('-5,HYPERLINK("http://x.test")')).toBe(`'-5,HYPERLINK("http://x.test")`)
    for (const cell of ['-5; +3%', 'Support 24,300; -0.5%; held', '"-5"', '-1,24,050.50', '-;+5'])
      expect(inertCell(cell)).toBe(cell)
  })

  it('keeps a cell that starts with a quote one cell when it is pasted', () => {
    const quoted = { ...model, headers: ['Name', 'Note'], rows: [['"Airtel" Bharti', '"-5']] }
    const text = tableTsv({ ...quoted, kinds: ['text', 'text'] })
    expect(readBack(text, '\t').filter(Boolean)).toEqual(['Name', 'Note', '"Airtel" Bharti', '"-5'])
  })

  it('leaves no formula whichever separator a spreadsheet splits at', () => {
    const signs = [...'=+-@1a", ;\t\n']
    const cells = signs.flatMap((a) =>
      signs.flatMap((b) => signs.flatMap((c) => signs.map((d) => a + b + c + d)))
    )
    const model = {
      headers: ['First', 'Second'],
      rows: cells.map((cell) => [cell, `x${cell}`]).concat(cells.map((cell) => ['x', cell])),
      kinds: ['text', 'text'] as ColumnKind[],
      columnOf: new Map(),
    }
    const running = new Set<string>()
    for (const [text, own] of [[tableCsv(model), ','] as const, [tableTsv(model), '\t'] as const]) {
      for (const separator of [',', ';', '\t']) {
        for (const field of readBack(text, separator)) {
          const start = field.replace(/^[\s"]+/, '')
          if (!/^[=+\-@]/.test(start)) continue
          // Split at another separator than the file's own, a figure is
          // followed by the cells after it, and runs no more than it did.
          const parts = start
            .split(/[,;\t\r\n]/)
            .map((part) => part.replace(/^[\s"]+|[\s"]+$/g, ''))
          const judged = separator === own ? parts : parts.slice(0, 1)
          const figures = judged.every((part) => isBlank(part) || parseFigure(part) !== null)
          if (!figures) running.add(`${JSON.stringify(field)} at ${JSON.stringify(separator)}`)
        }
      }
    }
    expect([...running].slice(0, 20)).toEqual([])
  })

  it('writes tab-separated text for pasting into a spreadsheet', () => {
    expect(tableTsv({ ...model, kinds: [...model.kinds] }).split('\r\n')[2]).toBe(
      'Bharti "Airtel"\t₹ 9,12,000 Cr\tline break'
    )
  })
})

describe('answerLinks', () => {
  it('lists each page once, in the order the answer names them, by its site', () => {
    const text = [
      'From [Screener](https://www.screener.in/company/RELIANCE/) and',
      'https://www.nseindia.com/get-quotes/equity?symbol=RELIANCE.',
      'Again [here](https://www.screener.in/company/RELIANCE/).',
    ].join(' ')
    expect(answerLinks(text)).toEqual([
      { url: 'https://www.screener.in/company/RELIANCE/', label: 'screener.in' },
      {
        url: 'https://www.nseindia.com/get-quotes/equity?symbol=RELIANCE',
        label: 'nseindia.com',
      },
    ])
  })

  it('names a site once though the answer links two of its pages', () => {
    const text =
      '[a](https://www.screener.in/company/RELIANCE/) [b](https://www.screener.in/company/BHARTIARTL/)'
    expect(answerLinks(text)).toEqual([
      { url: 'https://www.screener.in/company/RELIANCE/', label: 'screener.in' },
    ])
  })

  it('ignores links that are not web pages and keeps at most five', () => {
    expect(answerLinks('[x](javascript:alert(1)) [y](mailto:a@b.c)')).toEqual([])
    const many = Array.from({ length: 8 }, (_, i) => `https://site${i}.example/`).join(' ')
    expect(answerLinks(many)).toHaveLength(5)
  })
})

describe('tableLinks', () => {
  const first = '| A | B |\n| --- | --- |\n| x | 1 |'
  const second = '| C | D |\n| --- | --- |\n| y | 2 |'
  const text = [
    'From [MCX](https://www.mcxindia.com/market-data):',
    '',
    first,
    '',
    'From [Screener](https://www.screener.in/company/RELIANCE/):',
    '',
    second,
  ].join('\n')
  const span = (table: string) => [text.indexOf(table), text.indexOf(table) + table.length] as const

  it('gives each table the sites linked since the table before it', () => {
    expect(tableLinks(text, ...span(first)).map((link) => link.label)).toEqual(['mcxindia.com'])
    expect(tableLinks(text, ...span(second)).map((link) => link.label)).toEqual(['screener.in'])
  })

  it('falls back to every site in the answer when none is linked near the table', () => {
    const late = `${first}\n\nSee [NSE](https://www.nseindia.com/).`
    expect(tableLinks(late, 0, first.length).map((link) => link.label)).toEqual(['nseindia.com'])
  })
})
