import path from 'node:path'
import { build, type Plugin } from 'vite'
import { describe, expect, it } from 'vitest'
import { viewLanguage } from '../../../vite/viewLanguage'

/**
 * Desktop: no file of a country's borders is in the built app. The library's
 * map leaves parts of India out of India
 * (`docs/web-sync/agent-cards-2027-01-01.md`), so the plugin takes its map
 * parts out, and a build that would hold one all the same fails.
 */

const LIBRARY = path.join(
  process.cwd(),
  'node_modules',
  '@openuidev',
  'dashboard-library',
  'dist',
  'index.mjs'
)

interface Built {
  modules: string[]
  text: string
}

/** What a build of a module holds, the packages every page shares left out. */
async function built(entry: string, plugins: Plugin[]): Promise<Built> {
  const result = await build({
    configFile: false,
    logLevel: 'silent',
    plugins,
    build: {
      write: false,
      minify: false,
      lib: { entry, formats: ['es'] },
      rolldownOptions: { external: [/^(react|react-dom|recharts|zod)($|\/)/, /^@openuidev\//] },
    },
  })
  const outputs = (Array.isArray(result) ? result : [result]).flatMap((each) =>
    'output' in each ? each.output : []
  )
  const chunks = outputs.filter((file) => file.type === 'chunk')
  return {
    modules: chunks.flatMap((chunk) => chunk.moduleIds).map((id) => id.replaceAll('\\', '/')),
    text: chunks.map((chunk) => chunk.code).join('\n'),
  }
}

const BORDERS = /\/(world-atlas|us-atlas|topojson-client)\//
const DRAWS_MAP = /\/d3-geo\/|\/(GeoMap|PointMap|mapHelpers|atlas)\.mjs$/

describe('the files of borders', () => {
  it('are in the library as it ships, and a build without the plugin holds them', async () => {
    const { modules, text } = await built(LIBRARY, [])
    expect(modules.filter((id) => BORDERS.test(id)).length).toBeGreaterThan(2)
    expect(text).toContain('Kazakhstan')
  })

  it('are not in a build with the plugin, nor is a map', async () => {
    const { modules, text } = await built(LIBRARY, [viewLanguage()])
    expect(modules.length).toBeGreaterThan(200)
    expect(modules.filter((id) => BORDERS.test(id) || DRAWS_MAP.test(id))).toEqual([])
    expect(text).not.toContain('Kazakhstan')
  })

  it('fail the build when anything brings them back', async () => {
    const bringing = (source: string): Plugin => ({
      name: 'bringing',
      enforce: 'pre',
      resolveId: (id) => (id.endsWith('brings-borders') ? '\0entry' : null),
      load: (id) => (id === '\0entry' ? source : null),
    })
    for (const source of [
      'import borders from "world-atlas/countries-50m.json"; export default borders',
      'export default () => import("us-atlas/states-10m.json")',
    ]) {
      await expect(built('brings-borders', [bringing(source), viewLanguage()])).rejects.toThrow(
        'OpenAlgo Desktop ships none'
      )
    }
    const copied = 'export default {"type":"Topology","arcs":[[[1,2],[3,4]]],"objects":{}}'
    await expect(built('brings-borders', [bringing(copied), viewLanguage()])).rejects.toThrow(
      "holds a map's borders"
    )
  })
})
