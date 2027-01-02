import { type QueryKey, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import {
  agentErrorMessage,
  agentQueryKeys,
  type CheckBack,
  cancelCheckBack,
  cancelWatch,
  type Watch,
} from '@/api/agent'
import {
  type AutomationSwitches,
  getAutomationSwitches,
  listBotCheckBacks,
  listBotWatches,
  type RoutineBotRef,
  type RoutineScope,
  routineKeys,
  setAutomationsPaused,
  setBotAutomations,
  setCheckBackPaused,
  setWatchPaused,
} from '@/api/agentRoutines'

export interface UseAutomationSwitchesResult {
  /** Null until read. */
  switches: AutomationSwitches | null
  /** A bot's "Automations on", as asked while the change is saved; on until read. */
  botOn: (bot: RoutineBotRef) => boolean
  switchingBot: (bot: RoutineBotRef) => boolean
  /** Whether a bot holds something from an imported file; the server asks again when one is saved. */
  holdsAFile: (bot: RoutineBotRef) => boolean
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
    holdsAFile: (ref) => read.data?.from_file.includes(String(ref)) === true,
    setBotOn: (ref, on) => {
      if (!(String(ref) in asked)) bot.mutate({ ref, on })
    },
    pausing: pause.isPending,
    setPausedAll: (paused) => pause.mutate(paused),
    error,
  }
}

interface Pausable {
  id: number
  conversation_id: number
}

export interface UseActiveResult<T extends Pausable> {
  items: readonly T[]
  loading: boolean
  error: string | null
  busy: (item: T) => boolean
  setPaused: (item: T, paused: boolean) => void
  cancel: (item: T) => void
}

interface ActiveSource<T extends Pausable> {
  key: QueryKey
  every: QueryKey
  chatKey: (conversationId: number) => QueryKey
  list: () => Promise<T[]>
  pause: (item: T, paused: boolean) => Promise<T>
  cancel: (item: T) => Promise<void>
  noun: string
  plural: string
}

function useActive<T extends Pausable>(source: ActiveSource<T>): UseActiveResult<T> {
  const client = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState<ReadonlySet<number>>(new Set())
  const listing = useQuery({ queryKey: source.key, queryFn: source.list })
  const mark = (id: number, on: boolean) =>
    setPending((current) => {
      const next = new Set(current)
      if (on) next.add(id)
      else next.delete(id)
      return next
    })
  const settle = (item: T) =>
    Promise.all([
      client.invalidateQueries({ queryKey: source.every }),
      client.invalidateQueries({ queryKey: source.chatKey(item.conversation_id) }),
    ]).finally(() => mark(item.id, false))
  const pause = useMutation({
    mutationFn: ({ item, paused }: { item: T; paused: boolean }) => source.pause(item, paused),
    onMutate: ({ item }) => {
      setError(null)
      mark(item.id, true)
    },
    onError: (failure) =>
      setError(agentErrorMessage(failure, `Could not change the ${source.noun}`)),
    onSettled: (_saved, _failure, { item }) => settle(item),
  })
  const drop = useMutation({
    mutationFn: source.cancel,
    onMutate: (item) => {
      setError(null)
      mark(item.id, true)
    },
    onError: (failure) =>
      setError(agentErrorMessage(failure, `Could not cancel the ${source.noun}`)),
    onSettled: (_done, _failure, item) => settle(item),
  })
  return {
    items: listing.data ?? [],
    loading: listing.isPending,
    error: listing.isError
      ? agentErrorMessage(listing.error, `Could not read the ${source.plural}`)
      : error,
    busy: (item) => pending.has(item.id),
    setPaused: (item, paused) => {
      if (!pending.has(item.id)) pause.mutate({ item, paused })
    },
    cancel: (item) => {
      if (!pending.has(item.id)) drop.mutate(item)
    },
  }
}

/** The watches still on, watching or paused, of a bot or of every bot. */
export function useActiveWatches(scope: RoutineScope): UseActiveResult<Watch> {
  return useActive<Watch>({
    key: routineKeys.watchesOf(scope),
    every: routineKeys.activeWatches(),
    chatKey: agentQueryKeys.watches,
    list: () => listBotWatches(scope),
    pause: (item, paused) => setWatchPaused(item.id, paused),
    cancel: (item) => cancelWatch(item.conversation_id, item.id),
    noun: 'watch',
    plural: 'watches',
  })
}

/** The check-backs still to come, waiting or paused, of a bot or of every bot. */
export function useActiveCheckBacks(scope: RoutineScope): UseActiveResult<CheckBack> {
  return useActive<CheckBack>({
    key: routineKeys.checkBacksOf(scope),
    every: routineKeys.activeCheckBacks(),
    chatKey: agentQueryKeys.checkBacks,
    list: () => listBotCheckBacks(scope),
    pause: (item, paused) => setCheckBackPaused(item.id, paused),
    cancel: (item) => cancelCheckBack(item.conversation_id, item.id),
    noun: 'check-back',
    plural: 'check-backs',
  })
}
