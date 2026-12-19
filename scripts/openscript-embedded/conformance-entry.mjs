/**
 * Desktop: the openscript conformance adapter (`scripts/adapter.mjs` of the
 * openscript repository at the pinned tag), run in QuickJS on the desktop's
 * own copy of the engine (`openalgo-script` from this repository's lockfile).
 * The case reading, the engine's answer and the comparison are the adapter's
 * own libraries, bundled unchanged; only `node:fs` and `node:path` are
 * replaced by the test host's read-only file access (`fs-shim.mjs`).
 */
import * as core from 'openalgo-script'
import { caseAnswer, caseResult } from '@openscript/scripts/lib/adapter-case.mjs'
import {
  barsHeader,
  caseFileMatcher,
  caseFileNames,
  channelNames,
  conformancePage,
  toleranceCaps,
} from '@openscript/scripts/lib/conformance-page.mjs'
import { frontEndWith } from '@openscript/scripts/lib/example-run.mjs'

/** Section 8: the profile the TypeScript engine claims. */
const PROFILE = 'strategy'

function engine() {
  const page = conformancePage()
  const fileNames = caseFileNames(page)
  const channels = channelNames(page)
  const header = barsHeader(page)
  const caps = toleranceCaps(page)
  if ([fileNames, channels, header, caps].includes(null)) {
    throw new Error('spec/conformance.md is not in the form the adapter reads')
  }
  return {
    core,
    compile: frontEndWith(core, core),
    page,
    caps,
    vocabulary: { isCaseFile: caseFileMatcher(fileNames), channels, barsHeader: header },
  }
}

/** `adapter --describe`, as JSON text. */
export function describe() {
  return core.canonicalise({
    name: 'openalgo-script',
    version: core.VERSION,
    profile: PROFILE,
    languageVersions: [...core.LANGUAGE_VERSIONS],
    schemaVersion: core.COMPILED_FORMAT_VERSION,
  })
}

/** `adapter <case-directory>`, as JSON text. */
export function result(directory) {
  return core.canonicalise(caseResult(directory, engine()))
}

/** `adapter --actual <case-directory>`, as JSON text. */
export function actual(directory) {
  const answer = caseAnswer(directory, engine())
  if (answer.error !== undefined) return core.canonicalise({ id: answer.id, error: answer.error })
  return core.canonicalise({
    id: answer.id,
    channels: answer.channels,
    unsupported: answer.unsupported,
  })
}
