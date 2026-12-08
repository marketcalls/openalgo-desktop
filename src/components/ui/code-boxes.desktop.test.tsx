/**
 * Desktop: the device code boxes take exactly the codes the desktop's own
 * server issues (`new_user_code` in `src-tauri/src/device_auth/codes.rs`).
 *
 * The boxes drop every character outside `userCodeCharacters`'s alphabet and
 * keep at most `USER_CODE_LENGTH`, both copies of the Rust constants. A letter
 * the server can issue but the boxes drop would leave a trader unable to type
 * the code a device shows, so these tests read the Rust source instead of
 * repeating its values.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { describe, expect, it } from 'vitest'
import { normalizeUserCode, USER_CODE_LENGTH, userCodeCharacters } from '@/lib/deviceReturn'
import { CodeBoxes } from './code-boxes'

const codesRs = readFileSync(join(process.cwd(), 'src-tauri/src/device_auth/codes.rs'), 'utf8')
const serverAlphabet = codesRs.match(/pub const USER_CODE_ALPHABET: &str = "([A-Z]+)";/)?.[1] ?? ''
const serverLength = Number(codesRs.match(/pub const USER_CODE_LENGTH: usize = (\d+);/)?.[1])

/** The boxes as the approval page sets them up for a device code. */
function DeviceCode() {
  const [value, setValue] = useState('')
  return (
    <>
      <label id="code-label" htmlFor="code">
        Code
      </label>
      <CodeBoxes
        id="code"
        labelledBy="code-label"
        length={USER_CODE_LENGTH}
        groupSize={USER_CODE_LENGTH / 2}
        value={value}
        onChange={setValue}
        keep={userCodeCharacters}
      />
    </>
  )
}

describe('the device code boxes and the desktop server', () => {
  it('read the server alphabet and length', () => {
    // A failed read would leave the checks below comparing nothing.
    expect(serverAlphabet).not.toBe('')
    expect(new Set(serverAlphabet).size).toBe(serverAlphabet.length)
    expect(serverLength).toBeGreaterThan(0)
  })

  it('keep every letter the server issues, in either case, and nothing else', () => {
    const printable = Array.from({ length: 0x7f - 0x20 }, (_, i) => String.fromCharCode(0x20 + i))
    const kept = printable.filter((c) => userCodeCharacters(c) !== '')
    const sorted = [...serverAlphabet].sort().join('')
    expect(kept.join('')).toBe(sorted + sorted.toLowerCase())
    for (const c of kept) expect(userCodeCharacters(c)).toBe(c.toUpperCase())
  })

  it('hold as many characters as a server code has', () => {
    expect(USER_CODE_LENGTH).toBe(serverLength)
    expect(userCodeCharacters(serverAlphabet)).toBe(serverAlphabet.slice(0, serverLength))
  })

  it('take a code the server shows, pasted with its dash, and draw it the same way', async () => {
    // Codes that between them use every letter of the alphabet.
    const count = Math.ceil(serverAlphabet.length / serverLength)
    const letters = serverAlphabet.repeat(2)
    const codes = Array.from({ length: count }, (_, n) =>
      letters.slice(n * serverLength, (n + 1) * serverLength)
    )
    const user = userEvent.setup()
    const { container } = render(<DeviceCode />)
    const field = screen.getByLabelText('Code')

    for (const code of codes) {
      const shown = `${code.slice(0, 4)}-${code.slice(4)}`
      await user.click(field)
      await user.paste(shown)

      expect(field).toHaveValue(code)
      expect(normalizeUserCode((field as HTMLInputElement).value)).toBe(code)
      expect(container.textContent).toBe(`Code${shown}`)
    }
  })
})
