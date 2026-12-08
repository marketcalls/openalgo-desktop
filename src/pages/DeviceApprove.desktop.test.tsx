/**
 * Desktop: the approval page's code boxes take exactly the codes the desktop's
 * own server issues and checks, read from the Rust source instead of repeated:
 * the device code from `new_user_code` in `src-tauri/src/device_auth/codes.rs`,
 * the authenticator code from `verify` in `src-tauri/src/security/totp.rs`.
 *
 * A letter the server can issue but the page's boxes drop would leave a trader
 * unable to type the code a device shows; a box count other than the server's
 * digits would send an authenticator code the server refuses. The page tests
 * carried from the web use only a few letters of the alphabet and never look
 * at the authenticator boxes, so these render the page itself.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Catalogue, PendingRequest } from '@/api/devices'
import { formatUserCode, USER_CODE_LENGTH, userCodeCharacters } from '@/lib/deviceReturn'
import { useAuthStore } from '@/stores/authStore'
import { checkA11y } from '@/test/a11y-utils'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import DeviceApprove from './DeviceApprove'

const rust = (path: string) => readFileSync(join(process.cwd(), 'src-tauri/src', path), 'utf8')
const codesRs = rust('device_auth/codes.rs')
const serverAlphabet = codesRs.match(/pub const USER_CODE_ALPHABET: &str = "([A-Z]+)";/)?.[1] ?? ''
const serverLength = Number(codesRs.match(/pub const USER_CODE_LENGTH: usize = (\d+);/)?.[1])
const serverDigits = Number(rust('security/totp.rs').match(/const DIGITS: u32 = (\d+);/)?.[1])

/** Server codes that between them use every letter of the alphabet. */
const everyLetter = Array.from(
  { length: Math.ceil(serverAlphabet.length / serverLength) },
  (_, n) => serverAlphabet.repeat(2).slice(n * serverLength, (n + 1) * serverLength)
)

const DONE = 'Done. Go back to your device; it signs in within a few seconds.'

const catalogue = (over: Partial<Catalogue> = {}): Catalogue => ({
  scopes: [
    {
      name: 'read:market',
      label: 'Market data',
      description: 'Quotes, depth and history.',
      grantable: true,
      default_ticked: true,
    },
  ],
  device_auth_enabled: true,
  write_enabled: true,
  has_api_key: true,
  password_fresh: true,
  password_needs_totp: false,
  approvals_locked: false,
  ...over,
})

const pending = (over: Partial<PendingRequest> = {}): PendingRequest => ({
  client_id: 'openalgo-mobile',
  client_name: 'OpenAlgo Mobile',
  device_name: 'Pixel 8',
  scopes: [{ name: 'read:market', label: 'Market data', description: 'Quotes.', ticked: true }],
  request_ip: '192.168.1.23',
  request_network: 'local network',
  request_host: '192.168.1.20:5000',
  host_recognised: true,
  age_seconds: 20,
  expires_in: 580,
  same_network: true,
  show_code: true,
  viewer_ip: '192.168.1.40',
  viewer_network: 'local network',
  user_code: 'BDKF-QRTW',
  ...over,
})

/** A request from another network: the trader types the code into boxes. */
const FAR: Partial<PendingRequest> = {
  request_ip: '49.36.12.7',
  request_network: 'internet',
  same_network: false,
  show_code: false,
  user_code: undefined,
}

/** The bodies the page posted, by path under `/devices/api`. */
let posted: Record<string, unknown> = {}

function serve(server: { catalogue: Catalogue; lookup: PendingRequest }) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status })
      if (init?.body) posted[url.replace('/devices/api', '')] = JSON.parse(String(init.body))
      if (url === '/auth/csrf-token') return json({ csrf_token: 'tok' })
      if (url === '/devices/api/catalogue') return json({ status: 'success', ...server.catalogue })
      if (url === '/devices/api/request/lookup') {
        return json({ status: 'success', request: server.lookup })
      }
      if (url === '/devices/api/request/approve') return json({ status: 'success', message: DONE })
      if (url === '/devices/api/confirm-password') {
        return json({ status: 'success', password_fresh: true })
      }
      return json({}, 404)
    })
  )
}

function open(path: string) {
  window.history.pushState({}, '', path)
  return render(<DeviceApprove />)
}

/** What the boxes beside `field` draw, the dash included. */
const drawn = (field: HTMLElement) => field.parentElement?.textContent

const boxes = (field: HTMLElement) =>
  field.parentElement?.querySelectorAll('[data-slot="code-box"]') ?? []

beforeEach(() => {
  posted = {}
  useAuthStore.setState({
    user: { username: 'trader', broker: null, isLoggedIn: false, loginTime: null },
    isAuthenticated: false,
    apiKey: null,
  })
})

afterEach(() => {
  vi.unstubAllGlobals()
  sessionStorage.clear()
  window.history.pushState({}, '', '/')
})

describe('the device code boxes and the desktop server', () => {
  it('read the server alphabet, code length and authenticator digits', () => {
    // A failed read would leave the checks below comparing nothing.
    expect(serverAlphabet).not.toBe('')
    expect(new Set(serverAlphabet).size).toBe(serverAlphabet.length)
    expect(serverLength).toBeGreaterThan(0)
    expect(serverDigits).toBeGreaterThan(0)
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

  it.each(everyLetter)('the page looks up %s pasted into its entry boxes', async (code) => {
    const user = userEvent.setup()
    serve({ catalogue: catalogue(), lookup: pending() })
    open('/device')
    const field = await screen.findByLabelText('Code shown on your device')

    await user.click(field)
    await user.paste(formatUserCode(code))
    expect(boxes(field)).toHaveLength(serverLength)
    expect(drawn(field)).toBe(formatUserCode(code))
    await user.click(screen.getByRole('button', { name: 'Continue' }))

    await screen.findByRole('button', { name: 'Approve' })
    expect(posted['/request/lookup']).toEqual({ user_code: formatUserCode(code) })
  })

  it.each(everyLetter)('the page sends %s pasted into its typed-code boxes', async (code) => {
    const user = userEvent.setup()
    serve({ catalogue: catalogue(), lookup: pending(FAR) })
    open('/device?user_code=BDKF-QRTW')
    const approve = await screen.findByRole('button', { name: 'Approve' })
    const field = screen.getByLabelText('Type the code your device shows')

    await user.click(field)
    await user.paste(formatUserCode(code))
    expect(boxes(field)).toHaveLength(serverLength)
    expect(drawn(field)).toBe(formatUserCode(code))
    await user.click(approve)

    await screen.findByText(DONE)
    expect(posted['/request/approve']).toMatchObject({ typed_code: formatUserCode(code) })
  })
})

describe('the authenticator code boxes and the desktop server', () => {
  const needsTotp = catalogue({ password_fresh: false, password_needs_totp: true })
  const typedDigits = '12345678901234'.slice(0, serverDigits)

  async function totpField() {
    serve({ catalogue: needsTotp, lookup: pending() })
    const view = open('/device?user_code=BDKF-QRTW')
    await screen.findByLabelText('Password')
    return { view, field: screen.getByLabelText('Authenticator code') }
  }

  it('draw one box a digit the server checks, with the numeric keypad and autofill', async () => {
    const { view, field } = await totpField()

    expect(boxes(field)).toHaveLength(serverDigits)
    expect(field).toHaveAttribute('inputmode', 'numeric')
    expect(field).toHaveAttribute('autocomplete', 'one-time-code')
    await checkA11y(view.container)
  })

  it('keep only digits, no more than the server checks', async () => {
    const user = userEvent.setup()
    const { field } = await totpField()

    await user.type(field, [...`${typedDigits}987`].map((d) => `a${d}`).join(''))

    expect(field).toHaveValue(typedDigits)
    expect(drawn(field)).toBe(typedDigits)
  })

  it('a pasted code replaces an earlier one and is the one confirmed', async () => {
    const user = userEvent.setup()
    const { field } = await totpField()
    const code = '97531864209753'.slice(0, serverDigits)
    await user.type(field, typedDigits)

    await user.click(field)
    await user.paste(`${code.slice(0, 3)} ${code.slice(3)}`)
    await user.type(screen.getByLabelText('Password'), 'correct-horse')
    await user.click(screen.getByRole('button', { name: 'Confirm password' }))

    // Approve is drawn before the confirmation, disabled until it succeeds.
    await waitFor(() => expect(screen.getByRole('button', { name: 'Approve' })).toBeEnabled())
    expect(posted['/confirm-password']).toEqual({ password: 'correct-horse', totp_code: code })
  })
})
