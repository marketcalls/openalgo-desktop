/**
 * Desktop: what the Agent's `indicator_help` reads is what the compiler in this
 * app says of its library. A bump of `openalgo-script` has to write it again:
 * `node scripts/agent/openscript-functions.mjs`.
 */

import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
// @ts-expect-error a script, without types
import { PAGE, page } from '../../../scripts/agent/openscript-functions.mjs'
import { compileSource } from './openscriptFiles'

describe('the functions indicator_help names', () => {
  const written = readFileSync(PAGE, 'utf8')

  it('are those of the compiler this app ships', () => {
    expect(written).toBe(page())
  })

  it('compile as they are named, and a planned one is not among them', async () => {
    const names = (JSON.parse(written) as { name: string }[]).map((one) => one.name)
    expect(names).not.toContain('order.qtyForRisk')
    expect(names).toEqual(expect.arrayContaining(['supertrend', 'ema', 'pos.avgPrice']))
    const script =
      'version 1\nstudy("S")\nx = supertrend(factor = 3, atrLen = 10)\nplot(x[0], "x", aqua)\n'
    expect((await compileSource('s.oscript', script)).ok).toBe(true)
  })
})
