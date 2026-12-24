import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useUpdateStore } from '@/stores/updateStore'
import { fireEvent, render, screen } from '@/test/test-utils'
import { updateStatus } from '@/test/updateStatus'
import Playground from './Playground'

vi.mock('@/hooks/useProfileMenuItems', () => ({ useProfileMenuItems: () => [] }))

beforeEach(() => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response('{}', { status: 200 }))
  )
})

describe('Playground header', () => {
  it('announces a newer version in its own header', async () => {
    useUpdateStore.setState({ status: updateStatus(), dialogOpen: false })
    render(<Playground />)
    fireEvent.click(
      await screen.findByRole('button', { name: 'OpenAlgo Desktop 1.1.0 is available' })
    )
    expect(useUpdateStore.getState().dialogOpen).toBe(true)
  })
})
