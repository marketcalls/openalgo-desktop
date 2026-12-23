/**
 * Desktop: access tokens for AI clients (MCP), shown on the API key page.
 *
 * The web connects hosted AI clients through OAuth; the desktop's first
 * version uses a token created here instead. A token is shown once, with the
 * ready-to-paste configuration for Claude Desktop and Claude Code. All calls
 * go through src/lib/desktop.ts.
 */

import { useCallback, useEffect, useState } from 'react'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'
import { MICRO, RULE } from '@/lib/classes'
import {
  createMcpToken,
  fetchMcpTokens,
  type McpClientConfig,
  type McpToken,
  revokeMcpToken,
} from '@/lib/desktop'
import { cn } from '@/lib/utils'
import { showToast } from '@/utils/toast'

const SCOPE_LABEL: Record<McpToken['scope'], string> = {
  read: 'Read only',
  read_write: 'Read and place orders',
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    showToast.success('Copied to clipboard')
  } catch {
    showToast.error('Copy failed. Select the text and copy it manually.')
  }
}

/** A titled block of text to paste elsewhere, with its own copy button. */
function CopyBlock({
  title,
  copyLabel,
  text,
  note,
  wrap = false,
}: {
  title: string
  copyLabel: string
  text: string
  note?: string
  /** A token wraps; a configuration keeps its lines and scrolls. */
  wrap?: boolean
}) {
  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between gap-2">
        <span className="min-w-0 text-sm leading-5 font-medium wrap-anywhere">{title}</span>
        <Button
          size="sm"
          variant="ghost"
          className="max-md:h-11 max-md:px-[15px] max-md:text-sm"
          aria-label={copyLabel}
          onClick={() => copy(text)}
        >
          Copy
        </Button>
      </div>
      <pre
        tabIndex={wrap ? undefined : 0}
        className={cn(
          'rounded-md bg-raised p-3 font-mono text-xs leading-5 text-foreground',
          wrap ? 'break-all whitespace-pre-wrap' : 'overflow-x-auto'
        )}
      >
        {text}
      </pre>
      {note && <p className="text-xs leading-4 text-text-2">{note}</p>}
    </div>
  )
}

export function McpTokens() {
  const [tokens, setTokens] = useState<McpToken[]>([])
  const [name, setName] = useState('Claude')
  const [scope, setScope] = useState<McpToken['scope']>('read')
  const [busy, setBusy] = useState(false)
  const [created, setCreated] = useState<{ token: string; config: McpClientConfig } | null>(null)

  const load = useCallback(async () => {
    setTokens(await fetchMcpTokens())
  }, [])

  useEffect(() => {
    void load()
  }, [load])

  const handleCreate = async () => {
    setBusy(true)
    try {
      const res = await createMcpToken(name.trim() || 'AI client', scope)
      setCreated({ token: res.token, config: res.client_config })
      await load()
    } catch (e) {
      showToast.error(e instanceof Error ? e.message : 'Could not create the token. Try again.')
    } finally {
      setBusy(false)
    }
  }

  const handleRevoke = async (id: number) => {
    try {
      await revokeMcpToken(id)
      showToast.success('Token revoked. AI clients using it are disconnected.')
      await load()
    } catch (e) {
      showToast.error(e instanceof Error ? e.message : 'Could not revoke the token. Try again.')
    }
  }

  const desktopConfig = created ? JSON.stringify(created.config.claude_desktop, null, 2) : ''

  return (
    <Card className="border-0 border-b">
      <CardHeader>
        <CardTitle>
          <h3>AI clients (MCP)</h3>
        </CardTitle>
      </CardHeader>
      <CardContent className="space-y-4">
        <p className="max-w-[640px] text-sm leading-5 text-text-2">
          Let Claude Desktop, Claude Code and other AI assistants read your account and market data,
          and if you allow it, place orders. Create a token for each client. Orders follow the
          analyzer mode switch, exactly like the API.
        </p>
        <div className="grid gap-3 md:grid-cols-[minmax(0,1fr)_13rem_auto] md:items-end">
          <div className="space-y-1.5">
            <Label htmlFor="mcp-token-name">Client name</Label>
            <Input
              id="mcp-token-name"
              className="h-11 md:h-9"
              value={name}
              maxLength={64}
              onChange={(e) => setName(e.target.value)}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="mcp-token-scope">Access</Label>
            <NativeSelect
              id="mcp-token-scope"
              className="md:h-9"
              value={scope}
              onChange={(e) => setScope(e.target.value as McpToken['scope'])}
            >
              <option value="read">{SCOPE_LABEL.read}</option>
              <option value="read_write">{SCOPE_LABEL.read_write}</option>
            </NativeSelect>
          </div>
          <Button
            variant="outline"
            className="h-11 px-[15px] md:h-9"
            onClick={handleCreate}
            disabled={busy}
          >
            Create token
          </Button>
        </div>

        {created ? (
          <section
            aria-label="New token"
            className={cn('space-y-3 rounded-md border border-line p-3 md:p-4', RULE)}
          >
            <p className="text-sm leading-5 font-medium">
              Copy this token now. It is shown only once.
            </p>
            <CopyBlock title="Token" copyLabel="Copy the token" text={created.token} wrap />
            <CopyBlock
              title="Claude Desktop (claude_desktop_config.json)"
              copyLabel="Copy the Claude Desktop configuration"
              text={desktopConfig}
            />
            <CopyBlock
              title="Claude Code"
              copyLabel="Copy the Claude Code command"
              text={created.config.claude_code}
              note={created.config.claude_code_note}
            />
            <Button variant="outline" className="h-11 md:h-8" onClick={() => setCreated(null)}>
              Done
            </Button>
          </section>
        ) : null}

        <div className="space-y-1.5">
          <h4 className={MICRO}>Active tokens</h4>
          {tokens.length === 0 ? (
            <p className="text-sm leading-5 text-text-2">No AI client tokens yet.</p>
          ) : (
            <ul className={cn('divide-y divide-grid border-y border-line', RULE)}>
              {tokens.map((t) => (
                <li
                  key={t.id}
                  className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2 text-sm leading-5"
                >
                  <span className="font-medium wrap-anywhere">{t.name}</span>
                  <Badge variant={t.scope === 'read_write' ? 'outline' : 'secondary'}>
                    {SCOPE_LABEL[t.scope]}
                  </Badge>
                  <code className="font-mono text-xs text-text-2">{t.token_prefix}...</code>
                  <span className="text-xs text-text-2">
                    {t.last_used_at ? `Last used ${t.last_used_at} UTC` : 'Not used yet'}
                  </span>
                  <Button
                    size="sm"
                    variant="danger-outline"
                    className="ml-auto max-md:h-11 max-md:px-[15px] max-md:text-sm"
                    aria-label={`Revoke ${t.name}`}
                    onClick={() => handleRevoke(t.id)}
                  >
                    Revoke
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </CardContent>
    </Card>
  )
}
