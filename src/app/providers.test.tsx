import { onlineManager, useMutation, useQuery } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { Providers } from './providers'

vi.mock('@/contexts/MarketDataContext', () => ({
  MarketDataProvider: ({ children }: { children: ReactNode }) => children,
}))

/** A page with the action of a button and one read, as the strategy page has. */
function Page({
  name,
  start,
  read,
}: {
  name: string
  start: () => Promise<string>
  read: () => Promise<string>
}) {
  const action = useMutation({ mutationFn: start })
  const { data } = useQuery({ queryKey: ['runs', name], queryFn: read, staleTime: 0 })
  return (
    <>
      <button type="button" onClick={() => action.mutate()}>
        Start
      </button>
      <p>{data ?? 'Nothing read'}</p>
      <p>{action.isPaused ? 'Waiting for the internet' : 'Not waiting'}</p>
    </>
  )
}

describe('while the computer has no internet', () => {
  beforeEach(() => onlineManager.setOnline(false))
  afterEach(() => onlineManager.setOnline(true))

  it('a button acts at once, and not again when the internet is back', async () => {
    const start = vi.fn(async () => 'started')
    render(
      <Providers>
        <Page name="button" start={start} read={async () => 'Flat'} />
      </Providers>
    )
    fireEvent.click(screen.getByRole('button', { name: 'Start' }))
    await waitFor(() => expect(start).toHaveBeenCalledTimes(1))
    expect(screen.getByText('Not waiting')).toBeInTheDocument()

    await act(async () => onlineManager.setOnline(true))
    expect(start).toHaveBeenCalledTimes(1)
  })

  it('a page still reads, and reads again when the internet is back', async () => {
    const read = vi.fn(async () => 'Flat')
    render(
      <Providers>
        <Page name="read" start={async () => ''} read={read} />
      </Providers>
    )
    expect(await screen.findByText('Flat')).toBeInTheDocument()
    expect(read).toHaveBeenCalledTimes(1)

    await act(async () => onlineManager.setOnline(true))
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2))
  })
})
