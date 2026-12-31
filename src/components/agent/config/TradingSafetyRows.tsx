/**
 * Trading safety: the settings the web exposes only through its settings API,
 * as two rows under the trading switch they qualify.
 *
 * Desktop addition (decision 1 of the 1.0.4 plan): on the desktop every
 * setting is reachable inside the app, so the kill switch, the order limits,
 * the analyzer-only rule and the bulk cancel and close permission get a
 * screen. The values travel through the web's own `PUT /agent/api/settings`,
 * so what the screen writes is exactly what an API client writes. What each
 * limit refuses is the order guard's; these rows store and show them.
 *
 * The kill switch is one press, never behind a Manage button, because it is
 * the one control a trader reaches for in a hurry. It sets both halves
 * together, the setting and the file, and it reads either one engaged: a file
 * created outside OpenAlgo stops the agent too, and the row says so.
 */

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { agentErrorMessage, agentQueryKeys, getSettings } from '@/api/agent'
import { getKillSwitch, killSwitchQueryKey, setKillSwitch } from '@/api/agentSafety'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import { SafetyLimitsForm } from './SafetyLimitsForm'
import { SettingsItem } from './SettingsList'
import { limitsStatus, type RowStatus } from './settingsStatus'

const KILL_SWITCH = 'Kill switch: stop every agent order'

export function KillSwitchRow() {
  const queryClient = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const state = useQuery({ queryKey: killSwitchQueryKey, queryFn: getKillSwitch })
  const save = useMutation({
    mutationFn: (engaged: boolean) => setKillSwitch(engaged),
    onSuccess: (next) => {
      setError(null)
      queryClient.setQueryData(killSwitchQueryKey, next)
      void queryClient.invalidateQueries({ queryKey: agentQueryKeys.settings() })
    },
    onError: (cause) => setError(agentErrorMessage(cause, 'Could not change the kill switch')),
  })

  const s = state.data
  const unread = state.isError
    ? agentErrorMessage(state.error, 'The kill switch could not be read')
    : null
  const status: RowStatus = unread
    ? { tone: 'attention', text: 'Unknown' }
    : !s
      ? { tone: null, text: 'Checking' }
      : s.engaged
        ? { tone: 'attention', text: 'Engaged: the agent sends no orders' }
        : { tone: null, text: 'Released' }
  const shown = error ?? unread

  return (
    <div>
      <SettingsItem
        title={KILL_SWITCH}
        status={status}
        control={
          <Switch
            checked={s?.engaged ?? false}
            disabled={!s || save.isPending}
            onCheckedChange={(next) => save.mutate(next)}
            aria-label={KILL_SWITCH}
          />
        }
      />
      {s ? (
        <div className="space-y-1 px-4 pb-4 text-xs text-muted-foreground">
          <p>
            {s.engaged
              ? 'Engaged. The agent places, modifies and cancels nothing, whatever you approve. Its read-only answers still work.'
              : 'Released. Orders the agent proposes still need your approval and must pass the limits below.'}
          </p>
          <p className="break-all">
            It is also engaged while this file exists, so you can stop the agent without opening
            OpenAlgo: <span className="font-mono">{s.path}</span>
          </p>
        </div>
      ) : null}
      {s?.by_file && !s.by_setting ? (
        <div className="px-4 pb-4">
          <Alert variant="warning">
            <AlertDescription>
              The file is there, so the switch stays engaged. Delete{' '}
              <span className="break-all font-mono">{s.path}</span> to release it.
            </AlertDescription>
          </Alert>
        </div>
      ) : null}
      {shown ? (
        <p role="alert" className="px-4 pb-4 text-sm text-loss">
          {shown}
        </p>
      ) : null}
    </div>
  )
}

export function OrderLimitsRow() {
  const [open, setOpen] = useState(false)
  const settings = useQuery({ queryKey: agentQueryKeys.settings(), queryFn: getSettings })
  const status: RowStatus = settings.isError
    ? { tone: 'attention', text: 'Could not be read' }
    : limitsStatus(settings.data?.data)

  return (
    <SettingsItem
      title="Order limits"
      status={status}
      action="Manage"
      open={open}
      onToggle={() => setOpen(!open)}
    >
      <p className="text-sm text-muted-foreground">
        The limits every order the agent proposes must pass, checked again after you approve it.
        When your API key's order mode is Semi-Auto, an order you approve in the chat is not sent:
        it waits in the Action Center until you place it there.
      </p>
      {settings.isPending ? (
        <Skeleton className="h-64 w-full" />
      ) : settings.isError ? (
        <Alert variant="destructive">
          <AlertDescription>
            {agentErrorMessage(settings.error, 'The order limits could not be loaded')}
          </AlertDescription>
        </Alert>
      ) : (
        <SafetyLimitsForm settings={settings.data.data} defaults={settings.data.defaults} />
      )}
    </SettingsItem>
  )
}
