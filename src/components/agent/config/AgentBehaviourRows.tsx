/**
 * How the agent answers: your own instructions, and how hard it thinks when
 * neither the chat nor the model says.
 *
 * Desktop addition (decision 1 of the 1.0.4 plan): the web keeps both settings
 * behind its settings API, with no screen. They travel through the same
 * `PUT /agent/api/settings`.
 */

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useId, useState } from 'react'
import {
  type AgentSettings,
  type AgentSettingsUpdate,
  agentErrorMessage,
  agentQueryKeys,
  getSettings,
  type ReasoningEffort,
  updateSettings,
} from '@/api/agent'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { Textarea } from '@/components/ui/textarea'
import { REASONING_CHOICES } from '@/lib/agent/reasoning'
import { SettingsItem } from './SettingsList'
import { instructionsStatus, type RowStatus } from './settingsStatus'

/** The server's cap on the instructions (D-014), checked here first. */
export const MAX_SYSTEM_PROMPT_CHARS = 20_000
export const SYSTEM_PROMPT_TOO_LONG =
  'Your instructions can be at most 20,000 characters. Longer ones do not fit in what the agent reads, so shorten them and save again.'

const UNREAD: RowStatus = { tone: 'attention', text: 'Could not be read' }

/** Save some settings, showing the saved values at once and the reason when it fails. */
function useSaveSettings(noun: string, onSaved?: (next: AgentSettings) => void) {
  const queryClient = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const save = useMutation({
    mutationFn: (changes: AgentSettingsUpdate) => updateSettings(changes),
    onMutate: () => setError(null),
    onSuccess: (next) => {
      onSaved?.(next)
      void queryClient.invalidateQueries({ queryKey: agentQueryKeys.settings() })
    },
    onError: (cause) => setError(agentErrorMessage(cause, `Could not save ${noun}`)),
  })
  return { save, error, setError }
}

export function InstructionsRow() {
  const id = useId()
  const [open, setOpen] = useState(false)
  // Null while nothing was typed, so a refetch shows what is stored.
  const [typed, setTyped] = useState<string | null>(null)
  const settings = useQuery({ queryKey: agentQueryKeys.settings(), queryFn: getSettings })
  const { save, error, setError } = useSaveSettings('your instructions', () => setTyped(null))

  const stored = settings.data?.data.system_prompt ?? ''
  const text = typed ?? stored
  const length = text.trim().length

  return (
    <SettingsItem
      title="Your own instructions"
      status={settings.isError ? UNREAD : instructionsStatus(settings.data?.data)}
      action={stored.trim() ? 'Manage' : 'Write'}
      open={open}
      onToggle={() => setOpen(!open)}
    >
      {settings.isPending ? (
        <Skeleton className="h-32 w-full" />
      ) : settings.isError ? (
        <p role="alert" className="text-sm text-loss">
          {agentErrorMessage(settings.error, 'Your instructions could not be read')}
        </p>
      ) : (
        <form
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault()
            if (length > MAX_SYSTEM_PROMPT_CHARS) {
              setError(SYSTEM_PROMPT_TOO_LONG)
              return
            }
            save.mutate({ system_prompt: text })
          }}
        >
          <Label htmlFor={`${id}-prompt`}>Instructions</Label>
          <Textarea
            id={`${id}-prompt`}
            rows={6}
            value={text}
            onChange={(event) => setTyped(event.target.value)}
            aria-describedby={`${id}-prompt-hint`}
          />
          <p id={`${id}-prompt-hint`} className="text-xs text-muted-foreground">
            They replace the built-in instructions. The safety rules and the details of your session
            always stay. Leave this blank to use the built-in instructions.{' '}
            {length.toLocaleString('en-IN')} of {MAX_SYSTEM_PROMPT_CHARS.toLocaleString('en-IN')}{' '}
            characters.
          </p>
          {error ? (
            <p role="alert" className="text-sm text-loss">
              {error}
            </p>
          ) : null}
          <Button
            type="submit"
            size="sm"
            disabled={save.isPending || text.trim() === stored.trim()}
          >
            {save.isPending ? 'Saving' : 'Save'}
          </Button>
        </form>
      )}
    </SettingsItem>
  )
}

export function ReasoningRow() {
  const settings = useQuery({ queryKey: agentQueryKeys.settings(), queryFn: getSettings })
  const { save, error } = useSaveSettings('the reasoning')
  const effort = settings.data?.data.default_reasoning_effort
  const choice = REASONING_CHOICES.find((entry) => entry.value === effort)

  return (
    <div>
      <SettingsItem
        title="Reasoning"
        status={settings.isError ? UNREAD : { tone: null, text: choice?.hint ?? 'Checking' }}
        control={
          <Select
            value={effort ?? ''}
            disabled={!effort || save.isPending}
            onValueChange={(next) =>
              save.mutate({ default_reasoning_effort: next as ReasoningEffort })
            }
          >
            <SelectTrigger aria-label="Reasoning" className="w-32 max-md:h-11">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {REASONING_CHOICES.map((entry) => (
                <SelectItem key={entry.value} value={entry.value}>
                  {entry.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        }
      />
      <p className="px-4 pb-4 text-xs text-muted-foreground">
        How hard a model that can reason thinks when neither the chat nor the model's own row says.
      </p>
      {error ? (
        <p role="alert" className="px-4 pb-4 text-sm text-loss">
          {error}
        </p>
      ) : null}
    </div>
  )
}
