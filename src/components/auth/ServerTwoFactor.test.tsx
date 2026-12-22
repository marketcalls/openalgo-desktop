import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@/test/test-utils'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))
vi.mock('@/api/client', () => ({ webClient: client }))

import ServerTwoFactor from './ServerTwoFactor'

// Server (docs/server-build.md, W6): two-factor sign-in is off until the
// trader turns it on, and the key is shown only after the password.

const KEY = 'JBSWY3DPEHPK3PXP'

function status(on: boolean) {
  client.get.mockResolvedValue({ data: { totp_required_for_login: on } })
}

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
})

describe('Two-factor sign-in on the server', () => {
  it('asks for the password before it shows a key, then needs a code', async () => {
    status(false)
    client.post.mockResolvedValueOnce({ data: { totp_secret: KEY, qr_code: 'cXI=' } })
    render(<ServerTwoFactor />)
    const button = await screen.findByRole('button', { name: 'Turn on two-factor sign-in' })
    expect(screen.getByText(/recommended for a server reachable from the internet/)).toBeTruthy()
    expect(button).toBeDisabled()
    expect(screen.queryByText(KEY)).toBeNull()
    fireEvent.change(screen.getByLabelText('Your current password'), {
      target: { value: 'Secret@123' },
    })
    fireEvent.click(button)
    expect(await screen.findByText(KEY)).toBeInTheDocument()
    expect(client.post).toHaveBeenCalledWith('/auth/2fa/enroll', { password: 'Secret@123' })

    // The answer to the code says it is on; the status is not read again.
    client.get.mockRejectedValue(new Error('offline'))
    client.post.mockResolvedValueOnce({ data: { status: 'success' } })
    fireEvent.change(screen.getByLabelText('Code from the app'), { target: { value: '123456' } })
    fireEvent.click(screen.getByRole('button', { name: 'Confirm and turn on' }))
    await waitFor(() =>
      expect(client.post).toHaveBeenLastCalledWith('/auth/2fa/enroll/confirm', {
        totp_code: '123456',
      })
    )
    expect(
      await screen.findByRole('button', { name: 'Turn off two-factor sign-in' })
    ).toBeInTheDocument()
    expect(screen.queryByText(KEY)).toBeNull()
  })

  it('shows a wrong password and no key', async () => {
    status(false)
    client.post.mockRejectedValueOnce(new Error('That is not your current password.'))
    render(<ServerTwoFactor />)
    fireEvent.change(await screen.findByLabelText('Your current password'), {
      target: { value: 'Wrong@1234' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Turn on two-factor sign-in' }))
    expect(await screen.findByText('That is not your current password.')).toBeInTheDocument()
    expect(screen.queryByLabelText('Code from the app')).toBeNull()
  })

  it('never shows a status it could not read as off, and reads it again when asked', async () => {
    client.get.mockRejectedValue(new Error('offline'))
    render(<ServerTwoFactor />)
    expect(
      await screen.findByText(/could not read whether two-factor sign-in is on/)
    ).toBeInTheDocument()
    expect(screen.queryByText(/^Off:/)).toBeNull()
    expect(screen.queryByRole('button', { name: 'Turn on two-factor sign-in' })).toBeNull()

    status(true)
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    expect(
      await screen.findByRole('button', { name: 'Turn off two-factor sign-in' })
    ).toBeInTheDocument()
    expect(screen.queryByText(/could not read whether/)).toBeNull()
  })

  it('turns it off with the password and a code, and names the lost-phone command', async () => {
    status(true)
    client.post.mockResolvedValueOnce({ data: { status: 'success' } })
    render(<ServerTwoFactor />)
    expect(await screen.findByText('sudo openalgo-ctl two-factor off')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Your current password'), {
      target: { value: 'Secret@123' },
    })
    fireEvent.change(screen.getByLabelText('Code from the app'), { target: { value: '654321' } })
    client.get.mockRejectedValue(new Error('offline'))
    fireEvent.click(screen.getByRole('button', { name: 'Turn off two-factor sign-in' }))
    await waitFor(() =>
      expect(client.post).toHaveBeenCalledWith('/auth/2fa/off', {
        password: 'Secret@123',
        totp_code: '654321',
      })
    )
    expect(
      await screen.findByRole('button', { name: 'Turn on two-factor sign-in' })
    ).toBeInTheDocument()
  })
})
