import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@/test/test-utils'
import { MessageComposer } from './MessageComposer'

vi.mock('@/hooks/useSupportedExchanges', () => ({
  useSupportedExchanges: () => ({ isCrypto: false }),
}))

describe('the Playground message templates', () => {
  it.each([
    ['Depth 200 Levels - Full Depth', 'subscribe'],
    ['Unsubscribe Depth 200 - Unsubscribe', 'unsubscribe'],
  ])('fills in the 200-level depth message "%s"', async (option, action) => {
    const onChange = vi.fn()
    render(<MessageComposer value="" onChange={onChange} onSend={vi.fn()} />)
    screen.getByRole('combobox', { name: 'Message template' }).focus()
    await userEvent.keyboard('{Enter}')
    await userEvent.click(await screen.findByRole('option', { name: new RegExp(`^${option}`) }))
    expect(JSON.parse(onChange.mock.lastCall?.[0])).toMatchObject({ action, mode: 3, depth: 200 })
  })
})
