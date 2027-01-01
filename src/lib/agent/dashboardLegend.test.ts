import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import path from 'node:path'
import { describe, expect, it } from 'vitest'
import { legendMoreItem } from '../../../vite/dashboardLegend'

const LEGEND = path.join(
  path.dirname(createRequire(import.meta.url).resolve('@openuidev/dashboard-library')),
  'components',
  'shared',
  'Legend',
  'Legend.mjs'
)

describe("the dashboard library's legend", () => {
  it('makes the More button an item of its list', () => {
    const before = readFileSync(LEGEND, 'utf-8')
    expect(before.split('role: "listitem"')).toHaveLength(3)
    expect(legendMoreItem(before, LEGEND)?.split('role: "listitem"')).toHaveLength(4)
  })

  it('leaves other modules alone and stops the build when the legend changed', () => {
    expect(legendMoreItem('anything', '/a/Other.mjs')).toBeNull()
    expect(() => legendMoreItem('changed', LEGEND)).toThrow(/0 of/)
  })
})
