/**
 * A card's reads through the one route on the server, and what it is told when
 * a read does not answer.
 */

import { AxiosError, AxiosHeaders } from 'axios'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { readView, ViewReadError } from './viewData'

const client = vi.hoisted(() => ({ post: vi.fn() }))

vi.mock('@/api/client', () => ({ webClient: client }))

function refusal(status: number, body: unknown): AxiosError {
  const headers = new AxiosHeaders()
  return new AxiosError('refused', String(status), undefined, undefined, {
    status,
    statusText: '',
    headers,
    config: { headers },
    data: body,
  })
}

beforeEach(() => {
  client.post.mockReset()
})

describe('readView', () => {
  it('posts the chat, the name and the arguments to the one route', async () => {
    client.post.mockResolvedValue({
      data: {
        status: 'success',
        data: { quote: { ltp: 10 } },
        source: 'Quote INFY',
        as_of: 5,
        cached: true,
      },
    })

    const answer = await readView(7, 'quotes', { symbol: 'INFY', exchange: 'NSE' })

    expect(client.post).toHaveBeenCalledWith('/agent/api/view-data', {
      conversation_id: 7,
      tool: 'quotes',
      args: { symbol: 'INFY', exchange: 'NSE' },
    })
    expect(answer).toEqual({
      data: { quote: { ltp: 10 } },
      source: 'Quote INFY',
      asOf: 5,
      cached: true,
    })
  })

  it('says what the server said when it refuses, in its state', async () => {
    client.post.mockRejectedValue(
      refusal(403, { message: 'Notes only has its market tools off.', state: 'off' })
    )

    const failed = await readView(7, 'quotes', {}).catch((error) => error)

    expect(failed).toBeInstanceOf(ViewReadError)
    expect(failed.message).toBe('Notes only has its market tools off.')
    expect(failed.state).toBe('off')
  })

  it('says a rate limit is one, whatever the body', async () => {
    client.post.mockRejectedValue(refusal(429, '<html>Too Many Requests</html>'))
    const failed = await readView(7, 'quotes', {}).catch((error) => error)
    expect(failed.state).toBe('rate_limited')
    expect(failed.message).not.toContain('<html>')
  })

  it('reads nothing before the chat is saved', async () => {
    const failed = await readView(null, 'quotes', {}).catch((error) => error)
    expect(failed.state).toBe('unsaved')
    expect(client.post).not.toHaveBeenCalled()
  })
})
