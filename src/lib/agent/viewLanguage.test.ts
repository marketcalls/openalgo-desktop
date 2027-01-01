import { readFileSync } from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'
import { changedViewLanguage } from '../../../vite/viewLanguage'

const MODULES = path.join(process.cwd(), 'node_modules', '@openuidev')
const HELPERS = path.join(
  MODULES,
  'intelligent-ui-library',
  'dist',
  'lib',
  'functions',
  'helpers.mjs'
)

/**
 * Desktop: what the plugin does to a view is in `OpenUiViz.missing.test.tsx` and
 * `OpenUiViz.hostile.test.tsx`.
 */
describe('the changes to the language of a view', () => {
  it('leaves every other module alone', () => {
    expect(changedViewLanguage('const sumOf = 1', '/src/lib/agent/viz.ts')).toBeNull()
  })

  it('fails the build when the library no longer reads as expected', () => {
    const source = readFileSync(HELPERS, 'utf8')
    expect(changedViewLanguage(source, HELPERS)).toContain(
      'if (values.includes(null)) return null;'
    )
    const changed = source.replace('if (!values.length) return 0;', 'if (!values.length) return 1;')
    expect(() => changedViewLanguage(changed, HELPERS)).toThrow('before upgrading @openuidev')
  })
})
