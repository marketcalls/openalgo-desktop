/** The link check fails closed: without OpenAlgo's yes there is no address to open. */

import { AxiosError, type AxiosResponse } from 'axios'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { checkViewLink } from './agentApps'

const client = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }))

vi.mock('./client', () => ({ webClient: client }))

const LINK = 'https://Draw.example.org/a board'

function answered(status: number, data: unknown): AxiosError {
  return new AxiosError('refused', undefined, undefined, undefined, {
    status,
    data,
  } as AxiosResponse)
}

describe('checkViewLink', () => {
  beforeEach(() => {
    client.post.mockReset()
  })

  it('gives back the address as OpenAlgo wrote it', async () => {
    const url = 'https://draw.example.org/a%20board'
    client.post.mockResolvedValue({ data: { status: 'success', data: { url } } })
    expect(await checkViewLink(7, 'a1', LINK)).toEqual({ ok: true, url })
    expect(client.post).toHaveBeenCalledWith('/agent/api/apps/7/link', { page: 'a1', url: LINK })
  })

  it('says why OpenAlgo refused it', async () => {
    const message = 'A view cannot open a page of OpenAlgo or of this computer.'
    client.post.mockRejectedValue(answered(403, { status: 'error', message }))
    expect(await checkViewLink(7, 'a1', LINK)).toEqual({ ok: false, message })
  })

  it.each([
    ['no answer came', () => client.post.mockRejectedValue(new AxiosError('down'))],
    ['the answer names no address', () => client.post.mockResolvedValue({ data: {} })],
    ['the answer is not ours', () => client.post.mockRejectedValue(answered(502, '<html>'))],
  ])('opens nothing when %s', async (_, answer) => {
    answer()
    const message = 'OpenAlgo could not check this link.'
    expect(await checkViewLink(7, 'a1', LINK)).toEqual({ ok: false, message })
  })
})
