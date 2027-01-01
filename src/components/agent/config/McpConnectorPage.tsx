import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, MoreHorizontal } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import {
  deleteMcpConnector,
  getMcpConnectors,
  type McpConnector,
  mcpErrorMessage,
  mcpQueryKeys,
  patchMcpConnector,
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { ConnectorLogo } from './ConnectorLogo'
import { McpConfiguration } from './McpConfiguration'
import { ConnectorBadgeView } from './McpConnectorCard'
import { McpOverview, type ServerActions, ServerOutcome, useServerActions } from './McpOverview'
import { McpPermissions } from './McpPermissions'
import { McpSignInButton, McpSignInProgress } from './McpSignIn'
import {
  CONNECTORS_PATH,
  type ConnectorEntry,
  entryAt,
  entryBadge,
  signInNeeded,
} from './mcpConnectors'
import { type McpSignIn, useMcpSignIn } from './useMcpSignIn'

const TABS = ['overview', 'configuration', 'permissions'] as const
type Tab = (typeof TABS)[number]

function tabOf(value: string | null): Tab {
  return TABS.find((tab) => tab === value) ?? 'overview'
}

function BackLink() {
  return (
    <Button asChild variant="ghost" size="sm" className="-ml-2">
      <Link to={CONNECTORS_PATH}>
        <ArrowLeft className="h-4 w-4" aria-hidden />
        Connectors
      </Link>
    </Button>
  )
}

function RemoveDialog({
  connector,
  open,
  onOpenChange,
}: {
  connector: McpConnector
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const queryClient = useQueryClient()
  const navigate = useNavigate()
  const [error, setError] = useState<string | null>(null)
  const remove = useMutation({
    mutationFn: () => deleteMcpConnector(connector.key),
    onMutate: () => setError(null),
    onSuccess: () => {
      onOpenChange(false)
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
      navigate(CONNECTORS_PATH)
    },
    onError: (cause) =>
      setError(mcpErrorMessage(cause, `OpenAlgo could not remove ${connector.title}.`)),
  })
  return (
    <AlertDialog open={open} onOpenChange={onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Remove {connector.title}?</AlertDialogTitle>
          <AlertDialogDescription>
            The agent stops using it on the next message. The header values and the sign-in saved
            for it are deleted with it.
          </AlertDialogDescription>
        </AlertDialogHeader>
        {error ? <p className="text-sm text-loss">{error}</p> : null}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={remove.isPending}>Cancel</AlertDialogCancel>
          <AlertDialogAction
            className={buttonVariants({ variant: 'destructive' })}
            disabled={remove.isPending}
            onClick={(event) => {
              event.preventDefault()
              remove.mutate()
            }}
          >
            {remove.isPending ? 'Removing' : 'Remove'}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

/** Switch every server of a connector on or off. */
function useEntrySwitch(entry: ConnectorEntry) {
  const queryClient = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const change = useMutation({
    mutationFn: (enabled: boolean) =>
      Promise.all(
        entry.servers
          .filter((server) => server.enabled !== enabled)
          .map((server) => patchMcpConnector(server.key, { enabled }))
      ),
    onMutate: () => setError(null),
    onError: (cause) =>
      setError(mcpErrorMessage(cause, `OpenAlgo could not switch ${entry.title}. Try again.`)),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })
    },
  })
  return { change, error }
}

type EntrySwitch = ReturnType<typeof useEntrySwitch>

function MoreActions({
  entry,
  actions,
  switching,
  onRemove,
}: {
  entry: ConnectorEntry
  actions: ServerActions
  switching: EntrySwitch
  onRemove: (() => void) | null
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button type="button" variant="outline" size="icon" aria-label="More actions">
          <MoreHorizontal className="h-4 w-4" aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {entry.servers.length === 1 ? (
          <DropdownMenuItem
            disabled={actions.test.isPending}
            onSelect={() => actions.test.mutate()}
          >
            Test again
          </DropdownMenuItem>
        ) : null}
        {entry.servers.some((server) => server.enabled) ? (
          <DropdownMenuItem
            disabled={switching.change.isPending}
            onSelect={() => switching.change.mutate(false)}
          >
            Turn off
          </DropdownMenuItem>
        ) : null}
        {onRemove ? <DropdownMenuItem onSelect={onRemove}>Remove</DropdownMenuItem> : null}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function AddAction({ switching }: { switching: EntrySwitch }) {
  return (
    <Button
      type="button"
      size="sm"
      disabled={switching.change.isPending}
      onClick={() => switching.change.mutate(true)}
    >
      {switching.change.isPending ? 'Adding' : 'Add'}
    </Button>
  )
}

function Header({
  entry,
  actions,
  signIn,
}: {
  entry: ConnectorEntry
  actions: ServerActions
  signIn: McpSignIn
}) {
  const first = entry.servers[0] as McpConnector
  const custom = entry.kind === 'custom' ? first : null
  const [removing, setRemoving] = useState(false)
  const switching = useEntrySwitch(entry)
  return (
    <header className="space-y-3">
      <BackLink />
      <div className="flex flex-wrap items-start gap-3">
        <ConnectorLogo connector={first} size="lg" />
        <div className="min-w-0 flex-1 space-y-1">
          <h2 className="text-lg font-semibold break-words">{entry.title}</h2>
          <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
            <span>{entry.subline}</span>
            {entry.added ? <ConnectorBadgeView badge={entryBadge(entry)} /> : null}
          </p>
        </div>
        <div className="flex items-center gap-2">
          {custom && signInNeeded(custom) ? (
            <McpSignInButton connector={custom} signIn={signIn} />
          ) : null}
          {entry.added ? null : <AddAction switching={switching} />}
          <MoreActions
            entry={entry}
            actions={actions}
            switching={switching}
            onRemove={custom ? () => setRemoving(true) : null}
          />
        </div>
      </div>
      <ServerOutcome actions={actions} />
      <McpSignInProgress title={entry.title} signIn={signIn} />
      {switching.error ? (
        <p role="alert" className="text-sm text-loss">
          {switching.error}
        </p>
      ) : null}
      {custom ? (
        <RemoveDialog connector={custom} open={removing} onOpenChange={setRemoving} />
      ) : null}
    </header>
  )
}

function Loaded({ entry }: { entry: ConnectorEntry }) {
  const [params, setParams] = useSearchParams()
  const tab = tabOf(params.get('tab'))
  const first = entry.servers[0] as McpConnector
  const actions = useServerActions(first)
  const signIn = useMcpSignIn(entry.title, () => undefined)
  const openTab = (next: string) =>
    setParams(next === 'overview' ? {} : { tab: next }, { replace: true })
  return (
    <div className="space-y-6">
      <Header entry={entry} actions={actions} signIn={signIn} />
      <Tabs value={tab} onValueChange={openTab}>
        <TabsList>
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="configuration">Configuration</TabsTrigger>
          <TabsTrigger value="permissions">Permissions</TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="pt-4">
          <McpOverview entry={entry} />
        </TabsContent>
        <TabsContent value="configuration" className="pt-4">
          <McpConfiguration servers={entry.servers} signIn={signIn} />
        </TabsContent>
        <TabsContent value="permissions" className="pt-4">
          <McpPermissions servers={entry.servers} />
        </TabsContent>
      </Tabs>
    </div>
  )
}

/** One connector's page: `/agent/config/connectors/<module or custom>/<name>`. */
export function McpConnectorPage({ kind, name }: { kind: string; name: string }) {
  const listing = useQuery({
    queryKey: mcpQueryKeys.list(),
    queryFn: getMcpConnectors,
    retry: false,
  })
  if (listing.isLoading) {
    return (
      <div className="space-y-3" aria-busy="true">
        <BackLink />
        <span className="sr-only">Loading the connector</span>
        <Skeleton className="h-6 w-48" />
        <Skeleton className="h-4 w-64" />
      </div>
    )
  }
  if (listing.isError) {
    return (
      <div className="space-y-3">
        <BackLink />
        <p role="alert" className="text-sm text-loss">
          {mcpErrorMessage(listing.error, 'OpenAlgo could not read the connectors.')}
        </p>
      </div>
    )
  }
  const entry = listing.data ? entryAt(listing.data, kind, name) : null
  if (!entry) {
    return (
      <div className="space-y-3">
        <BackLink />
        <p className="text-sm">
          There is no connector here. It may have been removed, or the address is not one OpenAlgo
          knows.
        </p>
      </div>
    )
  }
  return <Loaded key={`${entry.kind}/${entry.name}`} entry={entry} />
}
