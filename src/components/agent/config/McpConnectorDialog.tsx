import { useMutation, useQueryClient } from '@tanstack/react-query'
import { MoreHorizontal } from 'lucide-react'
import { type ReactNode, useId, useRef, useState } from 'react'
import {
  addMcpConnector,
  type McpConnector,
  type McpConnectorAdd,
  type McpProbe,
  mcpErrorMessage,
  mcpQueryKeys,
  probeMcpServer,
  startNewMcpSignIn,
} from '@/api/agentMcp'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { McpSignInProgress } from './McpSignIn'
import { InfoTip, McpSignInMethodFields } from './McpSignInMethod'
import { composedValue, type HeaderDraft, headerRowsProblem, headersFromPaste } from './mcpHeaders'
import {
  connectorUrlProblem,
  type PastedConnector,
  readMcpPaste,
  type SkippedServer,
  sameConnectorAddress,
} from './mcpPaste'
import { newSignInDraft, ownClientOf, type SignInDraft, signInDraftProblem } from './mcpSignInDraft'
import { useMcpSignIn } from './useMcpSignIn'

const MAX_TITLE = 80

function PasteBox({
  address,
  onFill,
}: {
  address: string
  onFill: (connector: PastedConnector) => void
}) {
  const id = useId()
  const hintId = useId()
  const pasteRef = useRef<HTMLTextAreaElement>(null)
  const [message, setMessage] = useState<string | null>(null)
  const [choices, setChoices] = useState<PastedConnector[]>([])
  const [skipped, setSkipped] = useState<SkippedServer[]>([])

  const read = () => {
    const field = pasteRef.current
    const text = field?.value ?? ''
    if (field) field.value = ''
    const paste = readMcpPaste(text)
    setChoices([])
    setSkipped([])
    if (!paste) {
      setMessage('Paste something first.')
      return
    }
    if (!paste.ok) {
      setMessage(paste.message)
      return
    }
    setMessage(null)
    setSkipped(paste.skipped)
    const match = paste.connectors.find((connector) => sameConnectorAddress(connector.url, address))
    if (match) onFill(match)
    else if (paste.connectors.length === 1) onFill(paste.connectors[0] as PastedConnector)
    else setChoices(paste.connectors)
  }

  return (
    <div className="rounded-md border border-border px-3 py-2">
      <div className="space-y-2">
        <Label htmlFor={id}>Paste a connector</Label>
        <p id={hintId} className="text-xs text-muted-foreground">
          A claude mcp add line, an mcpServers block or a vendor's connector.json for this address.
          It fills in the name and headers. The box is cleared as soon as it is read, and header
          values are sent only when you add the connector.
        </p>
        <Textarea
          ref={pasteRef}
          id={id}
          aria-describedby={hintId}
          rows={3}
          spellCheck={false}
          autoComplete="off"
          className="font-mono text-xs"
        />
        <Button type="button" size="sm" variant="outline" onClick={read}>
          Fill in
        </Button>
        {message ? <p className="text-sm text-loss">{message}</p> : null}
        {skipped.map((item) => (
          <p key={item.name} className="text-xs text-muted-foreground">
            Skipped {item.name}: {item.reason}
          </p>
        ))}
        {choices.length > 1 ? (
          <div className="space-y-2">
            <p className="text-sm">That lists {choices.length} servers. Choose the one to add:</p>
            <div className="flex flex-wrap gap-2">
              {choices.map((choice) => (
                <Button
                  key={`${choice.name}-${choice.url}`}
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => {
                    setChoices([])
                    onFill(choice)
                  }}
                >
                  {choice.title}
                </Button>
              ))}
            </div>
          </div>
        ) : null}
      </div>
    </div>
  )
}

interface Details {
  title: string
  useFor: string
  signIn: SignInDraft
}

function headerValues(rows: HeaderDraft[]): Record<string, string> {
  return Object.fromEntries(
    rows.filter((row) => row.name.trim()).map((row) => [row.name.trim(), composedValue(row)])
  )
}

function detailsFrom(probe: McpProbe, pasted: PastedConnector | null): Details {
  const headers = pasted ? headersFromPaste(pasted.headers) : []
  // A key in a pasted configuration is used, unless the server signs people in.
  const signsIn = probe.detected === 'oauth' || probe.detected === 'auto'
  const method = headers.length > 0 && !signsIn ? 'header' : probe.detected
  return {
    title: (pasted?.title || probe.name).slice(0, MAX_TITLE),
    useFor: pasted?.useFor ?? '',
    signIn: newSignInDraft(method, headers, probe.registration ? 'register' : 'own'),
  }
}

function bodyOf(probe: McpProbe, details: Details): McpConnectorAdd {
  const signIn = details.signIn
  return {
    url: probe.url,
    title: details.title.trim(),
    use_for: details.useFor.trim(),
    headers: headerValues(signIn.headers),
    auth_method: signIn.method,
    ...ownClientOf(signIn),
  }
}

function detailsProblem(details: Details): string | null {
  const title = details.title.trim()
  if (!title) return 'Enter a name for the connector.'
  if (title.length > MAX_TITLE) return `Keep the name under ${MAX_TITLE} characters.`
  return signInDraftProblem(details.signIn) ?? headerRowsProblem(details.signIn.headers)
}

function StepOne({
  url,
  setUrl,
  probing,
  onContinue,
  onCancel,
}: {
  url: string
  setUrl: (url: string) => void
  probing: boolean
  onContinue: () => void
  onCancel: () => void
}) {
  const urlId = useId()
  const urlProblem = url.trim() ? connectorUrlProblem(url) : null
  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault()
        onContinue()
      }}
    >
      <div className="space-y-1">
        <Label htmlFor={urlId}>Server URL</Label>
        <Input
          id={urlId}
          value={url}
          placeholder="https://mcp.example.com/mcp"
          spellCheck={false}
          autoComplete="off"
          className="font-mono text-xs"
          disabled={probing}
          onChange={(event) => setUrl(event.target.value)}
        />
        {urlProblem ? <p className="text-xs text-loss">{urlProblem}</p> : null}
      </div>
      <p className="text-xs text-muted-foreground">
        Only add connectors from developers you trust. A connector sees what the agent sends it, and
        OpenAlgo cannot check what its server does with it.
      </p>
      <DialogFooter>
        <Button type="button" variant="outline" disabled={probing} onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" disabled={probing || !url.trim() || urlProblem !== null}>
          {probing ? 'Looking' : 'Continue'}
        </Button>
      </DialogFooter>
    </form>
  )
}

function MoreMenu({
  disabled,
  onDescribe,
  onPaste,
}: {
  disabled: boolean
  onDescribe: () => void
  onPaste: () => void
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          disabled={disabled}
          aria-label="More options"
        >
          <MoreHorizontal className="h-4 w-4" aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={onDescribe}>Describe when to use it</DropdownMenuItem>
        <DropdownMenuItem onSelect={onPaste}>Paste a JSON config</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function StepTwo({
  probe,
  details,
  update,
  busy,
  progress,
  onBack,
  onSubmit,
  onPaste,
}: {
  probe: McpProbe
  details: Details
  update: (patch: Partial<Details>) => void
  busy: boolean
  /** The sign-in under way, where the trader signs in first. */
  progress: ReactNode
  onBack: () => void
  onSubmit: () => void
  /** Apply a pasted configuration; returns why it was not applied, or null. */
  onPaste: (connectors: PastedConnector) => string | null
}) {
  const titleId = useId()
  const useForId = useId()
  const [describing, setDescribing] = useState(details.useFor !== '')
  const [pasting, setPasting] = useState(false)
  const [pasteProblem, setPasteProblem] = useState<string | null>(null)
  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault()
        onSubmit()
      }}
    >
      <div className="space-y-1">
        <p className="flex items-center gap-1 text-sm font-medium">
          Server URL
          <InfoTip text="The address OpenAlgo looked at. Go Back to change it." />
        </p>
        <p className="font-mono text-xs break-all text-muted-foreground">{probe.url}</p>
      </div>
      <div className="flex items-end gap-2">
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex items-center gap-1">
            <Label htmlFor={titleId}>Name</Label>
            <InfoTip text="What you and the agent call this connector." />
          </div>
          <Input
            id={titleId}
            value={details.title}
            maxLength={MAX_TITLE}
            autoComplete="off"
            disabled={busy}
            onChange={(event) => update({ title: event.target.value })}
          />
        </div>
        <MoreMenu
          disabled={busy}
          onDescribe={() => setDescribing(true)}
          onPaste={() => setPasting(true)}
        />
      </div>
      {describing ? (
        <div className="space-y-1">
          <Label htmlFor={useForId}>Describe when to use it</Label>
          <Input
            id={useForId}
            value={details.useFor}
            autoComplete="off"
            disabled={busy}
            onChange={(event) => update({ useFor: event.target.value })}
          />
          <p className="text-xs text-muted-foreground">
            One sentence the agent reads to decide when to reach for it.
          </p>
        </div>
      ) : null}
      {pasting ? (
        <div className="space-y-1">
          <PasteBox
            address={probe.url}
            onFill={(connector) => {
              const problem = onPaste(connector)
              setPasteProblem(problem)
              if (!problem) {
                setPasting(false)
                if (connector.useFor) setDescribing(true)
              }
            }}
          />
          {pasteProblem ? (
            <p role="alert" className="text-sm text-loss">
              {pasteProblem}
            </p>
          ) : null}
        </div>
      ) : null}
      <McpSignInMethodFields
        draft={details.signIn}
        update={(patch) => update({ signIn: { ...details.signIn, ...patch } })}
        disabled={busy}
        detected={probe.detected}
        offer={probe}
      />
      {progress}
      <DialogFooter>
        <Button type="button" variant="outline" disabled={busy} onClick={onBack}>
          Back
        </Button>
        <Button type="submit" disabled={busy}>
          {details.signIn.method === 'oauth' ? 'Sign in' : busy ? 'Testing' : 'Test and add'}
        </Button>
      </DialogFooter>
    </form>
  )
}

export interface McpConnectorDialogProps {
  onClose: () => void
  /** A connector was saved, tested and switched on. */
  onAdded: (connector: McpConnector) => void
}

/**
 * Add a custom connector in two steps: look at its address, then choose how
 * it signs in. Nothing is saved until it answers with those settings.
 */
export function McpConnectorDialog({ onClose, onAdded }: McpConnectorDialogProps) {
  const queryClient = useQueryClient()
  const [url, setUrl] = useState('')
  const [probe, setProbe] = useState<McpProbe | null>(null)
  const [details, setDetails] = useState<Details | null>(null)
  const [problem, setProblem] = useState<string | null>(null)

  const [looking, setLooking] = useState(false)
  const look = async (address: string) => {
    const target = address.trim()
    setProblem(null)
    setLooking(true)
    try {
      const found = await queryClient.fetchQuery({
        queryKey: mcpQueryKeys.probe(target),
        queryFn: () => probeMcpServer(target),
        staleTime: 0,
        gcTime: 0,
        retry: false,
      })
      setProbe(found)
      setDetails(detailsFrom(found, null))
    } catch (cause) {
      setProblem(mcpErrorMessage(cause, 'OpenAlgo could not reach that address. Try again.'))
    } finally {
      setLooking(false)
    }
  }

  const add = useMutation({
    mutationFn: (body: McpConnectorAdd) => addMcpConnector(body),
    onMutate: () => setProblem(null),
    onSuccess: (connector) => {
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
      if (connector) onAdded(connector)
    },
    onError: (cause) =>
      setProblem(mcpErrorMessage(cause, 'OpenAlgo could not add the connector. Try again.')),
  })

  const title = details?.title.trim() || probe?.name || 'the connector'
  const signIn = useMcpSignIn(title, (connector) => {
    if (connector) onAdded(connector)
  })
  const leave = () => {
    signIn.cancel()
    onClose()
  }

  const paste = (connector: PastedConnector): string | null => {
    if (!probe) return null
    if (!sameConnectorAddress(connector.url, probe.url))
      return `That configuration is for ${connector.url}, not this address. Go Back to use that address instead.`
    setDetails(detailsFrom(probe, connector))
    return null
  }

  const submit = () => {
    if (!probe || !details) return
    const found = detailsProblem(details)
    setProblem(found)
    if (found) return
    const body = bodyOf(probe, details)
    if (body.auth_method === 'oauth') signIn.start(() => startNewMcpSignIn(body))
    else add.mutate(body)
  }

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : leave())}>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Add a custom connector</DialogTitle>
          <DialogDescription>
            {probe
              ? 'Choose how OpenAlgo signs in. It tests the connector with these settings before saving it.'
              : 'Connect the agent to a remote MCP server. OpenAlgo looks at the address first and saves nothing until the connector works.'}
          </DialogDescription>
        </DialogHeader>

        {probe && details ? (
          <StepTwo
            probe={probe}
            details={details}
            update={(patch) => setDetails({ ...details, ...patch })}
            busy={add.isPending || signIn.busy}
            progress={<McpSignInProgress title={title} signIn={signIn} />}
            onBack={() => {
              setProbe(null)
              setDetails(null)
              setProblem(null)
            }}
            onSubmit={submit}
            onPaste={paste}
          />
        ) : (
          <StepOne
            url={url}
            setUrl={setUrl}
            probing={looking}
            onContinue={() => {
              void look(url)
            }}
            onCancel={onClose}
          />
        )}

        {problem ? (
          <Alert variant="destructive">
            <AlertDescription>{problem}</AlertDescription>
          </Alert>
        ) : null}
      </DialogContent>
    </Dialog>
  )
}
