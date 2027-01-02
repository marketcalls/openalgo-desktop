#!/usr/bin/env node
/**
 * Write what `indicator_help` reads: every function of the OpenScript compiler
 * this app ships, how it is called, what it answers and its warmup.
 *
 * The compiler describes its own library, so nothing here is written by hand, and
 * `src/lib/trading/openscriptFunctions.test.ts` fails when the package was bumped
 * and this was not run again. A name the compiler plans and refuses (OS2020) is
 * left out.
 *
 * Usage, from the repository root: node scripts/agent/openscript-functions.mjs
 */

import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import * as engine from 'openalgo-script'

export const PAGE = 'src-tauri/src/agent/tools/backtest/functions.json'

const argument = ({ name, optional, defaultText }) => {
  if (!optional) return name
  return defaultText === undefined ? `${name}?` : `${name} = ${defaultText}`
}

/** The page's text, as the compiler describes its library now. */
export function page() {
  const rows = []
  for (const name of engine.describedNames()) {
    const ways = engine.libraryEntries(name).filter((one) => !one.planned)
    if (ways.length === 0) continue
    const prose = engine.proseFor(name) ?? {}
    rows.push({
      name,
      calls: ways.map((one) =>
        one.callable ? `${name}(${one.parameters.map(argument).join(', ')})` : name
      ),
      answers: prose.summary ?? '',
      warmup: prose.warmup ?? '',
    })
  }
  return `[\n${rows.map((one) => JSON.stringify(one)).join(',\n')}\n]\n`
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  writeFileSync(join(import.meta.dirname, '..', '..', PAGE), page())
}
