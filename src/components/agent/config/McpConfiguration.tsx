import { useMutation, useQueryClient } from '@tanstack/react-query'
import { type ReactNode, useId, useState } from 'react'
import {
  changeMcpSignIn,
  type McpAuthMethod,
  type McpConnector,
  type McpSavedHeader,
  mcpErrorMessage,
  mcpQueryKeys,
  updateMcpConnector,
} from '@/api/agentMcp'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { McpHeaderRows } from './McpHeaderRows'
import { McpSignInControls } from './McpSignIn'
import { McpSignInMethodFields } from './McpSignInMethod'
import { McpViewsSwitch } from './McpViewsSwitch'
import { composedValue, type HeaderDraft, headerRowsProblem, headersFromSaved } from './mcpHeaders'
import { connectorUrlProblem } from './mcpPaste'
import { movedKeyProblem, sameServer } from './mcpServerMove'
import {
  draftFor,
  METHOD_TEXT,
  ownClientOf,
  type SignInDraft,
  signInDraftProblem,
} from './mcpSignInDraft'
import type { McpSignIn } from './useMcpSignIn'

const MAX_TITLE = 80

function Row({
  label,
  badge,
  value,
  control,
  children,
}: {
  label: string
  badge?: string | null
  value?: ReactNode
  control?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="space-y-3 px-4 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-2 text-sm">
            {label}
            {badge ? (
              <span className="rounded bg-muted px-1.5 py-0.5 text-xs font-medium text-muted-foreground">
                {badge}
              </span>
            ) : null}
          </p>
          {value ? <div className="text-xs text-muted-foreground">{value}</div> : null}
        </div>
        {control}
      </div>
      {children}
    </div>
  )
}

function editedHeaders(rows: HeaderDraft[]): Record<string, string | true> {
  return Object.fromEntries(
    rows
      .filter((row) => row.name.trim())
      .map((row) => {
        const value = composedValue(row)
        return [row.name.trim(), value === '' && row.saved ? true : value]
      })
  )
}

const WAYS: { method: McpAuthMethod; title: string; text: string }[] = [
  { method: 'oauth', title: 'Sign in (OAuth)', text: METHOD_TEXT.oauth },
  { method: 'auto', title: 'Auto-connect', text: METHOD_TEXT.auto },
  {
    method: 'header',
    title: 'API key',
    text: 'A key or token you got from the service, sent in a header with every call.',
  },
  {
    method: 'none',
    title: 'No sign-in',
    text: 'The server answers anyone who has its address.',
  },
]

/** What a way is, and for a sign-in in use where it is. */
function wayText(way: (typeof WAYS)[number], connector: McpConnector): string {
  if (way.method !== connector.auth_method || !connector.sign_in) return way.text
  const auto = way.method === 'auto'
  switch (connector.sign_in.state) {
    case 'signed_in':
      return auto ? 'Connected with its own client ID.' : 'Signed in.'
    case 'expired':
      return 'OpenAlgo lost access. Reconnect to continue.'
    default:
      return auto ? 'Not connected. Reconnect to continue.' : 'Sign-in required.'
  }
}

/** What saving another way does, before it is done. */
function savingText(method: McpAuthMethod): string {
  return method === 'oauth'
    ? 'Saving switches the connector off until you have signed in and a test passes. The current way is removed.'
    : 'OpenAlgo tests this first and keeps the current way if the server refuses it.'
}

function Confirm({
  title,
  text,
  action,
  open,
  onOpenChange,
  onConfirm,
}: {
  title: string
  text: string
  action: string
  open: boolean
  onOpenChange: (open: boolean) => void
  onConfirm: () => void
}) {
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{text}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction
            className={buttonVariants({ variant: 'destructive' })}
            onClick={onConfirm}
          >
            {action}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

/** How OpenAlgo connects: one way in use; another is taken only once it answers. */
function ConnectsSection({ connector, signIn }: { connector: McpConnector; signIn: McpSignIn }) {
  const queryClient = useQueryClient()
  const active = connector.auth_method ?? 'none'
  const [draft, setDraft] = useState<SignInDraft | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [removingKey, setRemovingKey] = useState(false)
  const change = useMutation({
    mutationFn: (next: SignInDraft) =>
      changeMcpSignIn(connector.key, {
        auth_method: next.method,
        headers: editedHeaders(next.headers),
        ...ownClientOf(next),
      }),
    onMutate: () => setProblem(null),
    onSuccess: () => {
      setDraft(null)
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
    },
    onError: (cause) =>
      setProblem(mcpErrorMessage(cause, 'OpenAlgo could not change how it connects.')),
  })
  const save = () => {
    if (!draft) return
    const found = signInDraftProblem(draft) ?? headerRowsProblem(draft.headers)
    if (found) setProblem(found)
    else change.mutate(draft)
  }
  const cancel = () => {
    setDraft(null)
    setProblem(null)
  }
  const controlFor = (method: McpAuthMethod) => {
    if (draft) return null
    if (method !== active)
      return (
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => setDraft(draftFor(method, connector))}
        >
          Use this
        </Button>
      )
    if (method === 'oauth' || method === 'auto')
      return (
        <div className="flex flex-wrap gap-2">
          <McpSignInControls connector={connector} signIn={signIn} />
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={signIn.busy}
            onClick={() => setDraft({ ...draftFor(method, connector), client: 'own' })}
          >
            {method === 'auto' ? 'Replace client' : 'Use your own client'}
          </Button>
        </div>
      )
    if (method === 'header')
      return (
        <div className="flex gap-2">
          <Button
            type="button"
            size="sm"
            variant="outline"
            onClick={() => setDraft(draftFor('header', connector))}
          >
            Replace
          </Button>
          <Button
            type="button"
            size="sm"
            variant="danger-outline"
            onClick={() => setRemovingKey(true)}
          >
            Remove
          </Button>
        </div>
      )
    return null
  }
  return (
    <section className="space-y-2">
      <h3 className="text-sm font-medium">How OpenAlgo connects to {connector.title}</h3>
      <div className="divide-y divide-border rounded-md border border-line">
        {WAYS.map((way) => (
          <Row
            key={way.method}
            label={way.title}
            badge={way.method === active ? 'In use' : null}
            value={wayText(way, connector)}
            control={controlFor(way.method)}
          >
            {draft?.method === way.method ? (
              <div className="space-y-3 rounded-md border border-border p-3">
                <McpSignInMethodFields
                  draft={draft}
                  update={(patch) => setDraft({ ...draft, ...patch })}
                  disabled={change.isPending}
                  showMethod={false}
                />
                <p className="text-xs text-muted-foreground">{savingText(way.method)}</p>
                {problem ? (
                  <p role="alert" className="text-sm text-loss">
                    {problem}
                  </p>
                ) : null}
                <div className="flex gap-2">
                  <Button type="button" size="sm" disabled={change.isPending} onClick={save}>
                    {change.isPending ? 'Checking' : 'Save'}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={change.isPending}
                    onClick={cancel}
                  >
                    Cancel
                  </Button>
                </div>
              </div>
            ) : null}
          </Row>
        ))}
      </div>
      {problem && !draft ? (
        <p role="alert" className="text-sm text-loss">
          {problem}
        </p>
      ) : null}
      <Confirm
        title="Remove the API key?"
        text="OpenAlgo tests the server without it first, and keeps the key if the server refuses."
        action="Remove"
        open={removingKey}
        onOpenChange={setRemovingKey}
        onConfirm={() => change.mutate({ ...draftFor('none', connector), headers: [] })}
      />
    </section>
  )
}

interface DetailsForm {
  title: string
  useFor: string
  description: string
  url: string
  headers: HeaderDraft[]
}

function formOf(connector: McpConnector): DetailsForm {
  return {
    title: connector.title,
    useFor: connector.use_for,
    description: connector.description,
    url: connector.url,
    headers: headersFromSaved(connector.headers),
  }
}

function untouchedHeaders(rows: HeaderDraft[], saved: McpSavedHeader[]): boolean {
  const names = rows.map((row) => row.name.trim()).join('\n')
  return (
    names === saved.map((header) => header.name).join('\n') &&
    rows.every((row) => !row.value.trim())
  )
}

function sameForm(form: DetailsForm, connector: McpConnector): boolean {
  return (
    form.title === connector.title &&
    form.useFor === connector.use_for &&
    form.description === connector.description &&
    form.url === connector.url &&
    untouchedHeaders(form.headers, connector.headers)
  )
}

function savedDetails({ title, use_for, description, url, headers }: McpConnector): string {
  return JSON.stringify([title, use_for, description, url, headers])
}

/** The form once the saved connector changed: what the trader edited stays, the rest follows. */
function rebased(form: DetailsForm, was: McpConnector, now: McpConnector): DetailsForm {
  const saved = formOf(now)
  return {
    title: form.title === was.title ? saved.title : form.title,
    useFor: form.useFor === was.use_for ? saved.useFor : form.useFor,
    description: form.description === was.description ? saved.description : form.description,
    url: form.url === was.url ? saved.url : form.url,
    headers: untouchedHeaders(form.headers, was.headers) ? saved.headers : form.headers,
  }
}

/** Name, when to use it, what it offers and its address. A change switches it off until tested. */
function DetailsRows({ connector }: { connector: McpConnector }) {
  const queryClient = useQueryClient()
  const ids = { title: useId(), useFor: useId(), description: useId(), url: useId() }
  const [form, setForm] = useState<DetailsForm>(() => formOf(connector))
  // Adjusted while rendering, as React advises for state that follows a prop:
  // a change of how it connects saves new headers, which a later save must send.
  const [followed, setFollowed] = useState(connector)
  if (savedDetails(followed) !== savedDetails(connector)) {
    setFollowed(connector)
    setForm(rebased(form, followed, connector))
  }
  const [problem, setProblem] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)
  const dirty = !sameForm(form, connector)
  const save = useMutation({
    mutationFn: () =>
      updateMcpConnector(connector.key, {
        title: form.title.trim(),
        url: form.url.trim(),
        description: form.description.trim(),
        use_for: form.useFor.trim(),
        headers: editedHeaders(form.headers),
      }),
    onMutate: () => {
      setProblem(null)
      setSaved(false)
    },
    onSuccess: (row) => {
      if (row) setForm(formOf(row))
      setSaved(true)
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
    },
    onError: (cause) => setProblem(mcpErrorMessage(cause, 'OpenAlgo could not save the changes.')),
  })
  const submit = () => {
    const title = form.title.trim()
    const found = !title
      ? 'Enter a name for the connector.'
      : title.length > MAX_TITLE
        ? `Keep the name under ${MAX_TITLE} characters.`
        : (connectorUrlProblem(form.url) ??
          headerRowsProblem(form.headers) ??
          movedKeyProblem(form.headers, connector.url, form.url))
    if (found) setProblem(found)
    else save.mutate()
  }
  const update = (patch: Partial<DetailsForm>) => {
    setSaved(false)
    setForm({ ...form, ...patch })
  }
  return (
    <form
      className="space-y-4 rounded-md border border-line px-4 py-3"
      onSubmit={(event) => {
        event.preventDefault()
        submit()
      }}
    >
      <div className="space-y-1">
        <Label htmlFor={ids.title}>Name</Label>
        <Input
          id={ids.title}
          value={form.title}
          maxLength={MAX_TITLE}
          autoComplete="off"
          onChange={(event) => update({ title: event.target.value })}
        />
        <p className="text-xs text-muted-foreground">
          The agent calls it <span className="font-mono">{connector.key}</span>, which never
          changes.
        </p>
      </div>
      <div className="space-y-1">
        <Label htmlFor={ids.useFor}>Describe when to use it</Label>
        <Input
          id={ids.useFor}
          value={form.useFor}
          autoComplete="off"
          onChange={(event) => update({ useFor: event.target.value })}
        />
        <p className="text-xs text-muted-foreground">
          One sentence the agent reads to decide when to reach for it.
        </p>
      </div>
      <div className="space-y-1">
        <Label htmlFor={ids.description}>What it offers (optional)</Label>
        <Textarea
          id={ids.description}
          rows={2}
          value={form.description}
          onChange={(event) => update({ description: event.target.value })}
        />
      </div>
      <div className="space-y-1">
        <Label htmlFor={ids.url}>Server address</Label>
        <Input
          id={ids.url}
          value={form.url}
          spellCheck={false}
          autoComplete="off"
          className="font-mono text-xs"
          onChange={(event) => update({ url: event.target.value })}
        />
      </div>
      <div className="space-y-2">
        <p className="text-sm font-medium">Headers</p>
        <p className="text-xs text-muted-foreground">
          Sent with every call. Values are stored encrypted and never shown again.
        </p>
        <McpHeaderRows
          rows={form.headers}
          disabled={save.isPending}
          keeps={sameServer(connector.url, form.url)}
          onChange={(headers) => update({ headers })}
        />
      </div>
      {dirty ? (
        <p className="text-xs text-muted-foreground">
          Saving switches it off until a test passes with the new settings.
          {connector.sign_in && form.url.trim() !== connector.url
            ? ' Its sign-in is for the saved address, so you sign in again for a new one.'
            : null}
        </p>
      ) : null}
      {problem ? (
        <p role="alert" className="text-sm text-loss">
          {problem}
        </p>
      ) : null}
      {saved && !dirty ? (
        <p className="text-xs text-muted-foreground">
          Saved. Test the connection on the Overview tab, then switch it on.
        </p>
      ) : null}
      <Button type="submit" size="sm" disabled={!dirty || save.isPending}>
        {save.isPending ? 'Saving' : 'Save changes'}
      </Button>
    </form>
  )
}

/** The Configuration tab: how it signs in, and for one the trader added, its details. */
export function McpConfiguration({
  servers,
  signIn,
}: {
  servers: McpConnector[]
  signIn: McpSignIn
}) {
  const custom = servers.length === 1 && servers[0]?.source === 'custom' ? servers[0] : null
  const viewed = servers.filter((server) => server.has_views || !server.show_views)
  const views =
    viewed.length > 0 ? (
      <div className="divide-y divide-border rounded-md border border-line">
        {viewed.map((server) => (
          <McpViewsSwitch key={server.key} connector={server} />
        ))}
      </div>
    ) : null
  if (!custom) {
    return (
      <div className="space-y-6">
        <p className="rounded-md border border-line px-4 py-3 text-sm text-muted-foreground">
          Nothing to set up: it needs no key, and its address and tools are fixed by its review.
        </p>
        {views}
      </div>
    )
  }
  return (
    <div className="space-y-6">
      <ConnectsSection connector={custom} signIn={signIn} />
      {views}
      <DetailsRows key={custom.url} connector={custom} />
    </div>
  )
}
