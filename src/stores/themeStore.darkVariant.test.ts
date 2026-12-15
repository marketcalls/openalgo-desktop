import { act } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { darkVariantSelector } from '@/test/darkVariant'
import { type AppMode, type ThemeMode, useThemeStore } from './themeStore'

// Web #2743 (6d75ab61dd): Analyzer mode's palette is always dark, but the
// theme store takes the `dark` class off <html> there, so every `dark:` style
// was skipped and the page drew light-mode colours on the dark background.
const CASES: Array<[ThemeMode, AppMode, boolean]> = [
  ['light', 'live', false],
  ['dark', 'live', true],
  ['light', 'analyzer', true],
  ['dark', 'analyzer', true],
]

function apply(mode: ThemeMode, appMode: AppMode) {
  act(() => {
    const store = useThemeStore.getState()
    store.setAppMode('live')
    store.setMode(mode)
    store.setAppMode(appMode)
  })
}

afterEach(() => {
  apply('light', 'live')
})

describe('the dark variant', () => {
  it.each(CASES)('in %s mode, %s, applies dark styles: %s', (mode, appMode, dark) => {
    apply(mode, appMode)

    expect(document.body.matches(darkVariantSelector())).toBe(dark)
  })

  it('covers Analyzer mode, whose palette is always dark', () => {
    expect(darkVariantSelector()).toBe('.dark *, .analyzer *')
  })
})
