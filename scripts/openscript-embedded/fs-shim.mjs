/**
 * Desktop: `node:fs` for the conformance adapter's libraries when they run in
 * QuickJS (`build-test-bundles.mjs`). Only reads, through the test host's
 * global `openscriptFiles`, which answers paths relative to the openscript
 * checkout as the adapter's own cwd would. A missing file or folder is
 * answered as nothing (null or undefined); a listing marks each folder with
 * a trailing slash.
 */

function host() {
  const files = globalThis.openscriptFiles
  if (files === undefined) throw new Error('openscriptFiles is not installed')
  return files
}

function missing(path) {
  const error = new Error(`ENOENT: no such file or directory, '${path}'`)
  error.code = 'ENOENT'
  return error
}

export function existsSync(path) {
  return host().exists(String(path))
}

export function readFileSync(path) {
  const text = host().read(String(path))
  if (text == null) throw missing(path)
  return text
}

export function readdirSync(path, options) {
  const listed = host().list(String(path))
  if (listed == null) throw missing(path)
  const entries = listed.map((entry) => ({
    name: entry.endsWith('/') ? entry.slice(0, -1) : entry,
    directory: entry.endsWith('/'),
  }))
  if (options?.withFileTypes !== true) return entries.map((e) => e.name)
  return entries.map(({ name, directory }) => ({
    name,
    isFile: () => !directory,
    isDirectory: () => directory,
  }))
}

function readOnly() {
  throw new Error('The conformance run reads its cases and writes nothing')
}

export const writeFileSync = readOnly
export const mkdirSync = readOnly
