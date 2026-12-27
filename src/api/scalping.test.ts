import { beforeEach, expect, it, vi } from 'vitest'
import { scalpingApi } from './scalping'

const client = vi.hoisted(() => ({ post: vi.fn(), delete: vi.fn() }))
vi.mock('./client', () => ({ webClient: client }))

beforeEach(() => {
  vi.resetAllMocks()
  client.post.mockResolvedValue({ data: {} })
  client.delete.mockResolvedValue({ data: {} })
})

// OpenAlgo acts in its own mode when a request does not name one, so a field
// that went missing here would switch the check off without a sign.
it('names the mode the page shows in the body of each request that takes it as an argument', async () => {
  await scalpingApi.closeAll('live')
  await scalpingApi.cancelAll('analyze')
  await scalpingApi.deleteSL('NIFTY28OCT2625000CE', 'NFO', 'NRML', 'live')
  expect(client.post.mock.calls).toEqual([
    ['/scalping/api/close_all', { mode: 'live' }],
    ['/scalping/api/cancel_all', { mode: 'analyze' }],
  ])
  expect(client.delete.mock.calls).toEqual([
    [
      '/scalping/api/sl',
      {
        data: {
          symbol: 'NIFTY28OCT2625000CE',
          exchange: 'NFO',
          product: 'NRML',
          mode: 'live',
        },
      },
    ],
  ])
})
