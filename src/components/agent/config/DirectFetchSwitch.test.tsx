/** The web's `DirectFetchSwitch.test.tsx`; its routing cases are in `webSearchRouting.test.ts`. */

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { WebSearchConfig } from '@/api/agent'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import { DIRECT_FETCH_LABEL, DirectFetchSwitch } from './DirectFetchSwitch'

const api = vi.hoisted(() => ({ updateWebSearchConfig: vi.fn() }))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  ...api,
}))

function show(onSaved: (config: WebSearchConfig) => void) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <DirectFetchSwitch enabled onSaved={onSaved} />
    </QueryClientProvider>
  )
  return screen.getByRole('switch', { name: DIRECT_FETCH_LABEL })
}

describe('the direct read switch', () => {
  beforeEach(() => {
    api.updateWebSearchConfig.mockReset()
  })

  it('turns reading from this computer off and hands back the saved configuration', async () => {
    const saved = { fetch_direct: false, fetch_ready: false } as WebSearchConfig
    api.updateWebSearchConfig.mockResolvedValue(saved)
    const onSaved = vi.fn()
    const control = show(onSaved)
    expect(control).toBeChecked()

    await userEvent.click(control)

    expect(api.updateWebSearchConfig).toHaveBeenCalledWith({ fetch_direct: false })
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved))
  })

  it('says when the change was not saved', async () => {
    api.updateWebSearchConfig.mockRejectedValue({
      response: { data: { message: 'Could not reach OpenAlgo' } },
    })

    await userEvent.click(show(vi.fn()))

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not reach OpenAlgo')
  })
})
