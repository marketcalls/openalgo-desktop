/**
 * The web's security eval `xss-html-sink-unguarded` (web 9db96ade9), for the
 * desktop's pages: markup reaches the DOM only through the reviewed places
 * below. Clearing a host (`innerHTML = ''`) is always allowed; anything else
 * that writes HTML is listed with why it cannot carry text from outside, and
 * a new one fails until it is reviewed here.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC_DIR = join(process.cwd(), 'src')

/** Every non-test source file under src/. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return sources(path)
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : []
  })
}

const SINK =
  /\.(innerHTML|outerHTML)\s*=(?!=)|dangerouslySetInnerHTML|insertAdjacentHTML|document\.write\s*\(|\bnew Function\s*\(|(^|[^.\w])eval\s*\(/

/** A host being emptied: no markup goes in. */
const CLEARING = /\.innerHTML\s*=\s*(''|""|``)\s*$/

/** File -> how many writes of markup it makes, and why each is safe. */
const REVIEWED: Record<string, { count: number; why: string }> = {
  'components/scalping/ScalpChart.tsx': {
    count: 1,
    why: 'legendHtml escapes every text run (lib/trading/legend.test.ts)',
  },
  'lib/trading/terminal.ts': {
    count: 1,
    why: 'legendHtml escapes every text run (lib/trading/legend.test.ts)',
  },
  'pages/StraddleChart.tsx': {
    count: 1,
    why: 'tooltip of numbers formatted with toFixed and toLocaleString, the theme colours and the IST time',
  },
  'pages/CustomStraddle.tsx': {
    count: 1,
    why: 'tooltip of numbers formatted with toFixed and toLocaleString, the theme colours and the IST time',
  },
}

describe('HTML sinks', () => {
  it('are only the reviewed ones', () => {
    const found: Record<string, number> = {}
    for (const file of sources(SRC_DIR)) {
      const rel = relative(SRC_DIR, file).split('\\').join('/')
      for (const line of readFileSync(file, 'utf8').split('\n')) {
        if (SINK.test(line) && !CLEARING.test(line.trim())) {
          found[rel] = (found[rel] ?? 0) + 1
        }
      }
    }
    const reviewed = Object.fromEntries(Object.entries(REVIEWED).map(([f, r]) => [f, r.count]))
    expect(found).toEqual(reviewed)
  })
})
