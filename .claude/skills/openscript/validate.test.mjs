#!/usr/bin/env node
/**
 * `validate.mjs --install` writes the way the app's own save does
 * (`ScriptStore::write` and `check_save` in src-tauri/src/trading/scripts.rs;
 * web openalgo#2652): the size limits, a replaced source kept as `.bak`, both
 * files staged, the old program removed before the renames.
 *
 * Every install goes into a temporary folder through `--into <dir>`, never
 * the app's data folder.
 *
 *   node --test .claude/skills/openscript/validate.test.mjs
 */

import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, test } from 'node:test'

const VALIDATE = join(import.meta.dirname, 'validate.mjs')
const scratch = mkdtempSync(join(tmpdir(), 'openscript-install-'))
after(() => rmSync(scratch, { recursive: true, force: true }))

let drafts = 0
/** A study titled `title`, plus `padding` bytes of comment. */
function draft(title, padding = 0) {
  const at = join(scratch, `draft${++drafts}.oscript`)
  const pad = padding > 0 ? `// ${'x'.repeat(76)}\n`.repeat(Math.ceil(padding / 80)) : ''
  writeFileSync(at, `version 1\nstudy("${title}", overlay = true)\nplot(close, "Close")\n${pad}`)
  return at
}

function install(file, into) {
  const run = spawnSync(process.execPath, [VALIDATE, file, '--install', '--into', into, '--as', 'study.oscript'], {
    encoding: 'utf8',
  })
  return { status: run.status, out: `${run.stdout}${run.stderr}` }
}

/** The title the installed program was compiled from. */
function programTitle(folder) {
  return JSON.parse(readFileSync(join(folder, 'study.oscript.program.json'), 'utf8')).meta.title
}

test('a new script installs as its source and program, with nothing left staged', () => {
  const into = join(scratch, 'new')
  const run = install(draft('One'), into)
  assert.equal(run.status, 0, run.out)
  assert.deepEqual(readdirSync(into).sort(), ['study.oscript', 'study.oscript.program.json'])
  assert.equal(programTitle(into), 'One')
  assert.match(run.out, /will not see\s+these files/)
})

test('a replaced source is kept as .bak', () => {
  const into = join(scratch, 'replace')
  assert.equal(install(draft('One'), into).status, 0)
  const run = install(draft('Two'), into)
  assert.equal(run.status, 0, run.out)
  assert.match(readFileSync(join(into, 'study.oscript.bak'), 'utf8'), /study\("One"/)
  assert.match(readFileSync(join(into, 'study.oscript'), 'utf8'), /study\("Two"/)
  assert.equal(programTitle(into), 'Two')
  assert.deepEqual(readdirSync(into).sort(), ['study.oscript', 'study.oscript.bak', 'study.oscript.program.json'])
})

// An old program that cannot be written over in place: writing the source
// and then the program left the new source beside the old program, a run
// executing one script while the editor shows another.
test('the old program is removed, never left beside a new source', { skip: process.getuid?.() === 0 }, () => {
  const into = join(scratch, 'read-only-program')
  assert.equal(install(draft('One'), into).status, 0)
  chmodSync(join(into, 'study.oscript.program.json'), 0o444)
  const run = install(draft('Two'), into)
  assert.equal(run.status, 0, run.out)
  assert.match(readFileSync(join(into, 'study.oscript'), 'utf8'), /study\("Two"/)
  assert.equal(programTitle(into), 'Two')
})

test('a source over the app limit is refused and nothing is written', () => {
  const into = join(scratch, 'too-big')
  const run = install(draft('Big', 256 * 1024), into)
  assert.equal(run.status, 1, run.out)
  assert.match(run.out, /at most 262144 bytes/)
  assert.throws(() => readdirSync(into), { code: 'ENOENT' })
})
