import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'
import { ApproveWithCode } from './ApproveWithCode'

// The desktop window has no address bar: Connected devices links to the
// approval page, which asks for the device's code when opened without one
// (the page test, ConnectedDevices.test.tsx, checks it is there).
describe('ApproveWithCode', () => {
  it('links to the approval page', () => {
    render(
      <MemoryRouter>
        <ApproveWithCode />
      </MemoryRouter>
    )
    expect(screen.getByRole('link', { name: 'Approve a sign-in with a code' })).toHaveAttribute(
      'href',
      '/device'
    )
  })
})
