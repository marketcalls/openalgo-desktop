import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ShieldCheck } from 'lucide-react'
import { agentErrorMessage } from '@/api/agent'
import {
  type CommandBotRef,
  type CommandSettingsChange,
  commandQueryKeys,
  getCommandSettings,
  putCommandSettings,
} from '@/api/agentCommands'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { SENT_AT_ONCE } from '@/lib/agent/localServer'
import { LevelPicker } from './LevelPicker'

interface ApprovalsPageProps {
  bot: CommandBotRef
}

/** A bot's approval level: what it may save without asking. */
export function ApprovalsPage({ bot }: ApprovalsPageProps) {
  const client = useQueryClient()
  const settings = useQuery({
    queryKey: commandQueryKeys.settings(bot),
    queryFn: () => getCommandSettings(bot),
  })
  const save = useMutation({
    ...SENT_AT_ONCE,
    mutationFn: ({ bot, change }: { bot: CommandBotRef; change: CommandSettingsChange }) =>
      putCommandSettings(bot, change),
    onSuccess: (next, { bot }) => {
      client.setQueryData(commandQueryKeys.settings(bot), next)
      void client.invalidateQueries({ queryKey: commandQueryKeys.chats() })
    },
  })
  if (settings.isError) {
    return (
      <p role="alert" className="mx-1 text-[13px] text-destructive">
        {agentErrorMessage(settings.error, 'Could not read the approval level')}
      </p>
    )
  }
  if (!settings.data) return null
  const shown = settings.data
  return (
    <div data-approvals-page>
      {save.error ? (
        <p role="alert" className="mx-1 mb-2 text-[12px] text-destructive">
          {agentErrorMessage(save.error, 'Could not save that change')}
        </p>
      ) : null}
      <LevelPicker
        settings={shown}
        title="Approval level"
        note="Every chat with this bot follows this level. A chat can have its own, chosen beside its message box, even while the bot works."
        disabled={save.isPending}
        onPick={(change) => save.mutate({ bot, change })}
      />
      <Alert role="note" className="mt-3" data-orders-kept>
        <ShieldCheck aria-hidden />
        <AlertDescription className="text-[13px] leading-[1.45]">
          {shown.orders_kept}
        </AlertDescription>
      </Alert>
    </div>
  )
}
