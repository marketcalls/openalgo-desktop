/**
 * Desktop: the compiler, for the Rust tests of the embedded runner: a test
 * saves a strategy's compiled program as the chart's console does.
 */
import { canonicalise, check, DiagnosticBag, emit, parse, sourceFile } from 'openalgo-script'

/** The canonical compiled program of `text`; throws with the diagnostics. */
export function compile(name, text) {
  const file = sourceFile(name, text)
  const bag = new DiagnosticBag()
  const { program } = emit(file, check(file, parse(file, bag), bag), bag)
  if (program === undefined) {
    throw new Error(bag.ordered().map((d) => `${d.code} ${d.message}`).join('; '))
  }
  return canonicalise(program)
}
