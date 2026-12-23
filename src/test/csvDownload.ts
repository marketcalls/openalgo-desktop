import { vi } from 'vitest'

/**
 * What a page's CSV export writes, by name and text. jsdom's Blob cannot be
 * read back, so the text is taken as it goes in. Undo with
 * `vi.unstubAllGlobals()` and `vi.restoreAllMocks()`.
 */
export function captureCsv() {
  const files = { names: [] as string[], texts: [] as string[] }
  vi.stubGlobal(
    'Blob',
    class {
      constructor(parts: string[]) {
        files.texts.push(parts.join(''))
      }
    }
  )
  Object.assign(URL, { createObjectURL: () => 'blob:csv', revokeObjectURL: () => {} })
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
    this: HTMLAnchorElement
  ) {
    files.names.push(this.download)
  })
  return files
}

/** 04:00 IST on 23 December 2026, still the 22nd in UTC. */
export const EARLY_IN_INDIA = Date.parse('2026-12-22T22:30:00Z')
