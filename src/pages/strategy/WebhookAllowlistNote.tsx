// pages/strategy/WebhookAllowlistNote.tsx
// Desktop addition to the web's Webhook tab (docs-5): what the server does
// with a call it has no address for, which is every call through a tunnel.

import { HINT } from '@/components/strategy-module/strategyLook'
import { cn } from '@/lib/utils'

export function WebhookAllowlistNote() {
  return (
    <p className={cn(HINT, 'max-w-prose')}>
      An IP allowlist matches devices on your network only: a call through a tunnel (the built-in
      ngrok tunnel, Cloudflare Tunnel) or from this computer has no address OpenAlgo can match, so
      while the list has entries those calls are refused. TradingView reaches OpenAlgo through a
      tunnel: leave the list empty for it and keep the URL secret, it is what protects the webhook.
    </p>
  )
}
