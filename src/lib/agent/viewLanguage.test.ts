import { globSync, readFileSync } from 'node:fs'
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

  it('finds every module it changes among the installed ones', () => {
    const modules = [
      ...globSync('{lang-core,react-lang,intelligent-ui-library,dashboard-library}/dist/**/*.mjs', {
        cwd: MODULES,
      }).map((file) => path.join(MODULES, file)),
      path.join(process.cwd(), 'node_modules', 'zod', 'v4', 'core', 'core.js'),
    ]
    const changed = modules
      .filter((file) => changedViewLanguage(readFileSync(file, 'utf8'), file) !== null)
      .map((file) => path.relative(path.join(process.cwd(), 'node_modules'), file))
      .map((file) => file.replaceAll(path.sep, '/').replace('@openuidev/', ''))
      .map((file) => file.replace(/validation-[\w-]+/, 'validation'))
    const board = 'dashboard-library/dist/components'
    const parts = 'intelligent-ui-library/dist/lib'
    expect(changed.sort()).toEqual(
      [
        'lang-core/dist/validation.mjs',
        'react-lang/dist/index.mjs',
        'zod/v4/core/core.js',
        ...['Badge', 'Caption', 'Select', 'Table', 'Text', 'Title'].map(
          (name) => `${parts}/${name}/index.mjs`
        ),
        ...['data', 'helpers', 'text'].map((name) => `${parts}/functions/${name}.mjs`),
        ...['Donut', 'SegmentedBar', 'Treemap', 'Waterfall'].map(
          (name) => `${board}/composition/${name}/${name}.mjs`
        ),
        'dashboard-library/dist/lib/metrics/Kpi/index.mjs',
        ...['GeoMap', 'PointMap'].map(
          (name) => `dashboard-library/dist/lib/maps/${name}/index.mjs`
        ),
        `${board}/flow/Flow/Flow.mjs`,
        `${board}/flow/Funnel/Funnel.mjs`,
        `${board}/metrics/Kpi/Kpi.mjs`,
        `${board}/shared/PartNote/PartNote.mjs`,
        `${board}/tables/Table/Table.mjs`,
      ].sort()
    )
  })

  it('tells zod not to try code of its own, which the policy of the app refuses', () => {
    const core = path.join(process.cwd(), 'node_modules', 'zod', 'v4', 'core', 'core.js')
    expect(changedViewLanguage(readFileSync(core, 'utf8'), core)).toContain(
      '__zod_globalConfig = { jitless: true }'
    )
  })
})
