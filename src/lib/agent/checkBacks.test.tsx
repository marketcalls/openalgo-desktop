import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { expect, it, vi } from 'vitest'
import { useCheckBacks } from './checkBacks'

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listCheckBacks: async () => {
    throw new Error('offline')
  },
}))

it('says that the check-backs could not be read, rather than showing none', async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const { result } = renderHook(() => useCheckBacks(7), { wrapper })

  await waitFor(() => expect(result.current.error).toBe('Could not read the check-backs'))
})
