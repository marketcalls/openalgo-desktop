import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { BUILTIN_LOOK } from '@/lib/agent/mascot/look'
import { createAgentMessage } from '@/lib/agent/useAgentStream'
import { userBubbleTone } from '@/lib/agent/userBubble'
import { Message } from './Message'

const YELLOW = { ...BUILTIN_LOOK, color: 'yellow' }

describe("the trader's own message", () => {
  it("wears the bot's colour, with text that reads on it", () => {
    const asked = createAgentMessage('user', 'Buy one lot of NIFTY')
    render(<Message message={asked} look={YELLOW} colorBubble />)

    const bubble = screen.getByTestId('user-bubble')
    expect(userBubbleTone('yellow').ink).toBe('#111827')
    expect(bubble.style.backgroundImage).toContain('linear-gradient')
    expect(bubble.style.color).toBe('rgb(17, 24, 39)')
    expect(bubble).not.toHaveClass('bg-primary')
  })

  it("keeps the theme's colour when switched off", () => {
    render(<Message message={createAgentMessage('user', 'Hi')} look={YELLOW} />)

    expect(screen.getByTestId('user-bubble')).toHaveClass('bg-primary')
  })
})
