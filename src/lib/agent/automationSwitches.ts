import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { agentErrorMessage } from '@/api/agent'
import {
  type AutomationSwitches,
  getAutomationSwitches,
  type RoutineBotRef,
  type RoutineScope,
  routineKeys,
  setAutomationsPaused,
  setBotAutomations,
} from '@/api/agentRoutines'

export interface UseAutomationSwitchesResult {
  /** Null until read. */
  switches: AutomationSwitches | null
  /** A bot's "Automations on", as asked while the change is saved; on until read. */
  botOn: (bot: RoutineBotRef) => boolean
  switchingBot: (bot: RoutineBotRef) => boolean
  setBotOn: (bot: RoutineBotRef, on: boolean) => void
  pausing: boolean
  setPausedAll: (paused: boolean) => void
  error: string | null
}

/** Pause all and each bot's "Automations on" for a scope, kept current by the `agent_routines` event. */
export function useAutomationSwitches(scope: RoutineScope): UseAutomationSwitchesResult {
  const client = useQueryClient()
  const [asked, setAsked] = useState<Readonly<Record<string, boolean>>>({})
  const [error, setError] = useState<string | null>(null)
  const read = useQuery({
    queryKey: routineKeys.switches(scope),
    queryFn: () => getAutomationSwitches(scope),
  })
  const refresh = () => client.invalidateQueries({ queryKey: routineKeys.all() })
  const bot = useMutation({
    mutationFn: ({ ref, on }: { ref: RoutineBotRef; on: boolean }) => setBotAutomations(ref, on),
    onMutate: ({ ref, on }) => {
      setError(null)
      setAsked((current) => ({ ...current, [String(ref)]: on }))
    },
    onError: (failure) => setError(agentErrorMessage(failure, 'Could not change the automations')),
    onSettled: (_saved, _failure, { ref }) =>
      refresh().finally(() => setAsked(({ [String(ref)]: _done, ...rest }) => rest)),
  })
  const pause = useMutation({
    mutationFn: (paused: boolean) => setAutomationsPaused(paused),
    onMutate: () => setError(null),
    onError: (failure) => setError(agentErrorMessage(failure, 'Could not change Pause all')),
    onSettled: refresh,
  })
  return {
    switches: read.data ?? null,
    botOn: (ref) => asked[String(ref)] ?? read.data?.on[String(ref)] ?? true,
    switchingBot: (ref) => String(ref) in asked,
    setBotOn: (ref, on) => {
      if (!(String(ref) in asked)) bot.mutate({ ref, on })
    },
    pausing: pause.isPending,
    setPausedAll: (paused) => pause.mutate(paused),
    error,
  }
}
