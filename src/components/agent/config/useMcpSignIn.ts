import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import {
  cancelMcpSignIn,
  finishMcpSignIn,
  getMcpSignIn,
  type McpConnector,
  type McpSignInStatus,
  mcpErrorMessage,
  mcpQueryKeys,
} from '@/api/agentMcp'

const POLL_MS = 1500
const LOST = 'OpenAlgo lost track of this sign-in. Start it again.'

function endedSentence(flow: McpSignInStatus, title: string): string | null {
  switch (flow.state) {
    case 'failed':
      return flow.message ?? `Signing in to ${title} did not finish. Start it again.`
    case 'expired':
      return 'The sign-in took too long and was ended. Start it again.'
    default:
      return null
  }
}

/**
 * One sign-in to a connector, saved or being added. `start` opens the
 * service's page in a browser; once the browser came back, `connect` completes
 * it, and only then is anything saved. `onConnected` gets the connector, or
 * null when it was connected at once (Auto-connect).
 */
export function useMcpSignIn(title: string, onConnected: (connector: McpConnector | null) => void) {
  const queryClient = useQueryClient()
  const [flow, setFlow] = useState<McpSignInStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const refreshList = () => queryClient.invalidateQueries({ queryKey: mcpQueryKeys.list() })

  const settle = (next: McpSignInStatus) => {
    const open = next.state === 'waiting' || next.state === 'returned'
    setFlow(open ? next : null)
    if (!open) setError(endedSentence(next, title))
  }

  const waitingFor = flow?.state === 'waiting' ? flow.flow_id : null
  useQuery({
    queryKey: mcpQueryKeys.signIn(waitingFor ?? ''),
    queryFn: async () => {
      if (!waitingFor) return null
      try {
        const next = await getMcpSignIn(waitingFor)
        if (next.state !== 'waiting') settle(next)
        return next
      } catch (cause) {
        setFlow(null)
        setError(mcpErrorMessage(cause, LOST))
        return null
      }
    },
    enabled: waitingFor !== null,
    refetchInterval: POLL_MS,
    gcTime: 0,
    retry: false,
  })

  // react-doctor-disable-next-line react-doctor/query-mutation-missing-invalidation -- it ends a sign-in the server holds in memory: no connector changes, and the one query of that sign-in stops with `setFlow(null)`
  const cancelled = useMutation({ mutationFn: cancelMcpSignIn })
  const cancel = () => {
    if (flow) cancelled.mutate(flow.flow_id)
    setFlow(null)
  }

  const start = useMutation({
    mutationFn: (begin: () => Promise<McpSignInStatus>) => begin(),
    onMutate: () => {
      setError(null)
      setFlow(null)
    },
    onSuccess: (started) => {
      if (started.state === 'succeeded') {
        void refreshList()
        onConnected(null)
      } else if (started.state !== 'waiting' || !started.authorization_url) {
        setError('OpenAlgo did not get a sign-in page back, so nothing was opened. Try again.')
        if (started.flow_id) cancelled.mutate(started.flow_id)
      } else {
        setFlow(started)
        window.open(started.authorization_url, '_blank', 'noopener,noreferrer')
      }
    },
    onError: (cause) => {
      setError(
        mcpErrorMessage(cause, `OpenAlgo could not start signing in to ${title}. Try again.`)
      )
      void refreshList()
    },
  })

  const connect = useMutation({
    mutationFn: finishMcpSignIn,
    onSuccess: (connector) => onConnected(connector),
    onError: (cause) => setError(mcpErrorMessage(cause, LOST)),
    onSettled: () => {
      setFlow(null)
      void refreshList()
    },
  })

  return {
    flow,
    error,
    /** Nothing else is started or changed meanwhile. */
    busy: start.isPending || connect.isPending || flow !== null,
    starting: start.isPending,
    connecting: connect.isPending,
    start: start.mutate,
    connect: () => {
      if (flow?.state === 'returned') connect.mutate(flow.flow_id)
    },
    cancel,
  }
}

export type McpSignIn = ReturnType<typeof useMcpSignIn>
