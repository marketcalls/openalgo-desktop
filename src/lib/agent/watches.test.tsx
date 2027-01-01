import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { expect, it, vi } from 'vitest'
import { priceText, useWatches } from './watches'

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listWatches: async () => {
    throw new Error('offline')
  },
}))

it('says that the watches could not be read, rather than showing none', async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const { result } = renderHook(() => useWatches(7), { wrapper })

  await waitFor(() => expect(result.current.error).toBe('Could not read the watches'))
})

it('shows a price with the digits of its tick, as the bot is told it', () => {
  expect(priceText(124450)).toBe('1,24,450.00')
  expect(priceText(83.4525)).toBe('83.4525')
  expect(priceText(0.0000125)).toBe('0.0000125')
})
