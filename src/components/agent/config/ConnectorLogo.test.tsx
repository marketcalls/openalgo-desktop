import { describe, expect, it } from 'vitest'
import type { McpServerInfo } from '@/api/agentMcp'
import { builtinConnector, customConnector } from '@/test/mcpFixtures'
import { fireEvent, render, screen } from '@/test/test-utils'
import { ConnectorLogo } from './ConnectorLogo'

const WITH_ICON: McpServerInfo = {
  name: 'acme',
  title: 'Acme',
  version: '',
  description: '',
  website_url: null,
  website_host: null,
  has_icon: true,
}

describe('ConnectorLogo', () => {
  it("shows the icon a custom server sent from OpenAlgo's own icon route", () => {
    render(<ConnectorLogo connector={customConnector({ server_info: WITH_ICON })} size="lg" />)

    const icon = screen.getByRole('img', { name: 'Acme research' })
    expect(icon).toHaveAttribute('src', '/agent/api/mcp/servers/acme/icon')
    expect(icon).toHaveAttribute('referrerpolicy', 'no-referrer')
    expect(icon).not.toHaveAttribute('srcset')
  })

  it('draws nothing for a built-in connector, or one whose server sent no icon', () => {
    for (const connector of [
      builtinConnector({ server_info: WITH_ICON }),
      customConnector({ server_info: { ...WITH_ICON, has_icon: false } }),
      customConnector({ server_info: WITH_ICON, key: '../../etc/passwd' }),
    ]) {
      const { container, unmount } = render(<ConnectorLogo connector={connector} />)
      expect(container.querySelector('img')).toBeNull()
      unmount()
    }
  })

  it('goes away when the icon cannot be loaded, leaving the plain-text name', () => {
    const { container } = render(
      <ConnectorLogo connector={customConnector({ server_info: WITH_ICON })} />
    )

    fireEvent.error(screen.getByRole('img'))
    expect(container.querySelector('img')).toBeNull()
  })
})
