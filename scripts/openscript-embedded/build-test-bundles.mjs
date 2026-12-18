/**
 * Desktop: builds the scripts the Rust tests of the embedded OpenScript runner
 * evaluate in QuickJS (docs/server-build.md, W4 and W12), into
 * `build/openscript-embedded/` (ignored by git, never embedded in the app):
 *
 * - `compile.js`: the compiler, so a test saves a real compiled program.
 * - `conformance.js` and `conformance.json`, when given an openscript
 *   checkout: the conformance adapter's libraries on this repository's copy
 *   of the engine, and where the checkout is (its cases and its
 *   `spec/conformance.md` are read from there).
 *
 *     node scripts/openscript-embedded/build-test-bundles.mjs [<openscript checkout>]
 *
 * The checkout must be at the tag of the engine version in package-lock.json
 * (CI checks out `marketcalls/openscript` at `v<version>`); a checkout whose
 * package.json names another version is refused.
 */
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'

const here = dirname(fileURLToPath(import.meta.url))
const root = resolve(here, '../..')
const out = resolve(root, 'build/openscript-embedded')

function engineVersion() {
  const lock = JSON.parse(readFileSync(resolve(root, 'package-lock.json'), 'utf8'))
  return lock.packages['node_modules/openalgo-script'].version
}

async function bundle(entry, name, alias = {}) {
  await build({
    configFile: false,
    logLevel: 'warn',
    publicDir: false,
    resolve: { alias },
    build: {
      outDir: out,
      emptyOutDir: false,
      sourcemap: false,
      minify: false,
      target: 'es2022',
      lib: { entry: resolve(here, entry), name, formats: ['iife'], fileName: () => `${name}.js` },
    },
  })
}

async function main() {
  mkdirSync(out, { recursive: true })
  await bundle('compile-entry.mjs', 'compile')
  const checkout = process.argv[2]
  if (checkout === undefined) return
  const openscript = resolve(checkout)
  const declared = JSON.parse(readFileSync(resolve(openscript, 'package.json'), 'utf8')).version
  const pinned = engineVersion()
  if (declared !== pinned) {
    throw new Error(
      `${openscript} is openscript ${declared}, and this repository runs openalgo-script ${pinned}. ` +
        `Check out the tag v${pinned}.`
    )
  }
  if (!existsSync(resolve(openscript, 'scripts/lib/adapter-case.mjs'))) {
    throw new Error(`${openscript} holds no conformance adapter (scripts/lib/adapter-case.mjs).`)
  }
  await bundle('conformance-entry.mjs', 'conformance', {
    '@openscript': openscript,
    'node:fs': resolve(here, 'fs-shim.mjs'),
    'node:path': resolve(here, 'path-shim.mjs'),
  })
  const commit = execFileSync('git', ['-C', openscript, 'rev-parse', 'HEAD'], { encoding: 'utf8' })
  writeFileSync(
    resolve(out, 'conformance.json'),
    `${JSON.stringify({ root: openscript, version: pinned, commit: commit.trim() }, null, 2)}\n`
  )
}

await main()
