import { type ReactNode, useState } from 'react'
import { connectorIconPath, type McpConnector } from '@/api/agentMcp'
import { cn } from '@/lib/utils'

const CONNECTOR_LOGO_PX = 24

/**
 * The one image a connector surface may show, always from OpenAlgo's own
 * route: the icon a custom server sent, which OpenAlgo checked and serves
 * sandboxed. Builtin connectors never get one, whatever the listing says.
 */
export function ConnectorLogo({
  connector,
  size = 'sm',
  fallback = null,
}: {
  connector: Pick<McpConnector, 'source' | 'title' | 'key' | 'server_info'>
  size?: 'sm' | 'lg'
  /** Shown for a connector with no icon. */
  fallback?: ReactNode
}) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null)
  const src =
    connector.source === 'custom' && connector.server_info?.has_icon
      ? connectorIconPath(connector.key)
      : null
  if (!src || src === failedSrc) return fallback
  return (
    <img
      src={src}
      alt={connector.title}
      width={CONNECTOR_LOGO_PX}
      height={CONNECTOR_LOGO_PX}
      className={cn('shrink-0 rounded-sm object-contain', size === 'lg' ? 'h-10 w-10' : 'h-6 w-6')}
      loading="lazy"
      decoding="async"
      draggable={false}
      referrerPolicy="no-referrer"
      onError={() => setFailedSrc(src)}
    />
  )
}
