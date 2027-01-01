/**
 * A bot's memory: the notes every chat with it reads, which the trader can edit,
 * and its changes, the latest of which can be undone.
 */

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AlertCircle, Loader2, Undo2, X } from 'lucide-react'
import { useId, useState } from 'react'
import {
  agentErrorMessage,
  agentQueryKeys,
  type BotMemory,
  type BotMemoryChange,
  clearBotMemoryChanges,
  getBotMemory,
  getBotMemoryChanges,
  type MemoryOwner,
  saveBotMemory,
  undoBotMemoryChange,
} from '@/api/agent'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import { Skeleton } from '@/components/ui/skeleton'
import { Textarea } from '@/components/ui/textarea'
import {
  changeActor,
  isMemoryConflict,
  type MemoryBot,
  memoryNearlyFull,
  memoryOwner,
  memoryUsage,
} from '@/lib/agent/memory'
import { formatRelative } from '@/lib/agent/relativeTime'
import { cn } from '@/lib/utils'
import { BotAvatar } from './BotAvatar'
import { LearnedSkills } from './LearnedSkills'

export interface MemoryPanelProps {
  open: boolean
  bot: MemoryBot | null
  onOpenChange: (open: boolean) => void
}

export function MemoryPanel({ open, bot, onOpenChange }: MemoryPanelProps) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent side="right" className="flex w-full flex-col gap-0 p-0 sm:max-w-md">
        {/* Keyed so each bot starts from its own notes. */}
        {open && bot && <MemoryForm key={memoryOwner(bot)} bot={bot} />}
      </SheetContent>
    </Sheet>
  )
}

/** A change, with the bot whose memory it is for and the revision it was made on. */
interface Edit {
  owner: MemoryOwner
  revision: number
}

function MemoryForm({ bot }: { bot: MemoryBot }) {
  const owner = memoryOwner(bot)
  const client = useQueryClient()
  const memory = useQuery({
    queryKey: agentQueryKeys.botMemory(owner),
    queryFn: () => getBotMemory(owner),
    staleTime: 0,
  })
  const changes = useQuery({
    queryKey: agentQueryKeys.botMemoryChanges(owner),
    queryFn: () => getBotMemoryChanges(owner),
    staleTime: 0,
  })
  const [draft, setDraft] = useState<string | null>(null)
  const [conflict, setConflict] = useState(false)

  const revision = memory.data?.revision ?? 0
  const stored = (saved: BotMemory, { owner }: Edit) => {
    client.setQueryData(agentQueryKeys.botMemory(owner), saved)
    void client.invalidateQueries({ queryKey: agentQueryKeys.botMemoryChanges(owner) })
    setDraft(null)
    setConflict(false)
  }
  const save = useMutation({
    mutationFn: async ({
      owner,
      revision,
      notes,
      latest,
    }: Edit & { notes: string; latest: boolean }) =>
      saveBotMemory(owner, notes, latest ? (await getBotMemory(owner)).revision : revision),
    onSuccess: stored,
    onError: (error) => setConflict(isMemoryConflict(error)),
  })
  const undo = useMutation({
    mutationFn: ({ owner, revision, change }: Edit & { change: BotMemoryChange }) =>
      undoBotMemoryChange(owner, change.id, revision),
    onSuccess: stored,
    onError: () => void memory.refetch(),
  })
  const unforget = useMutation({
    mutationFn: ({ owner, revision, notes, kept }: Edit & { notes: string; kept: string[] }) =>
      saveBotMemory(owner, notes, revision, kept),
    onSuccess: stored,
    onError: () => void memory.refetch(),
  })
  const clear = useMutation({
    mutationFn: ({ owner }: { owner: MemoryOwner }) => clearBotMemoryChanges(owner),
    onSuccess: (_done, { owner }) =>
      client.setQueryData(agentQueryKeys.botMemoryChanges(owner), []),
  })

  const notes = memory.data?.notes ?? ''
  const forgottenList = memory.data?.forgotten ?? []
  const shown = draft ?? notes
  const dirty = draft !== null && draft !== notes
  const reload = () => {
    setDraft(null)
    setConflict(false)
    save.reset()
    void memory.refetch()
    void changes.refetch()
  }
  const failure = failureOf({
    save: conflict ? null : save.error,
    undo: undo.error ?? unforget.error,
    clear: clear.error,
    load: memory.error,
  })

  return (
    <form
      className="flex min-h-0 flex-1 flex-col"
      onSubmit={(event) => {
        event.preventDefault()
        if (dirty) save.mutate({ owner, revision, notes: shown, latest: false })
      }}
    >
      <SheetHeader className="flex-row items-center gap-3 border-b border-border px-5 py-4">
        <BotAvatar name={bot.name} color={bot.color} faceColor={bot.face_color} shape={bot.shape} />
        <div className="min-w-0">
          <SheetTitle className="truncate">{bot.name}'s memory</SheetTitle>
          <SheetDescription className="text-xs">
            What it keeps across its chats. Every chat with it reads these notes.
          </SheetDescription>
        </div>
      </SheetHeader>

      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-5 py-4">
        {memory.isPending ? (
          <Skeleton className="h-48 w-full" />
        ) : (
          <NotesField memory={memory.data} value={shown} onChange={setDraft} />
        )}
        <ForgottenList
          phrases={forgottenList}
          disabled={dirty || unforget.isPending}
          onDrop={(phrase) => {
            const kept = forgottenList.filter((other) => other !== phrase)
            unforget.mutate({ owner, revision, notes, kept })
          }}
        />

        <ConflictNotice
          open={conflict}
          name={bot.name}
          saving={save.isPending}
          onReload={reload}
          onOverwrite={() => save.mutate({ owner, revision, notes: shown, latest: true })}
        />
        <FailureLine message={failure} />

        <section aria-label="Changes" className="space-y-2">
          <h3 className="text-sm font-medium">Changes</h3>
          <ChangesList
            changes={changes.isPending ? undefined : (changes.data ?? [])}
            revision={memory.data?.revision}
            dirty={dirty}
            undoing={undo.isPending}
            onUndo={(change) => undo.mutate({ owner, revision, change })}
          />
          {changes.data !== undefined && changes.data.length > 0 && (
            <ClearChanges disabled={clear.isPending} onClear={() => clear.mutate({ owner })} />
          )}
        </section>

        <LearnedSkills owner={owner} />
      </div>

      <SheetFooter className="flex-row items-center justify-end gap-2 border-t border-border px-5 py-3">
        {dirty && (
          <Button type="button" variant="ghost" onClick={reload}>
            Discard
          </Button>
        )}
        <Button type="submit" disabled={!dirty || save.isPending}>
          {save.isPending && <Loader2 className="h-4 w-4 animate-spin" aria-hidden />}
          Save
        </Button>
      </SheetFooter>
    </form>
  )
}

interface Failures {
  save: unknown
  undo: unknown
  clear: unknown
  load: unknown
}

function failureOf(errors: Failures): string | null {
  if (errors.save) return agentErrorMessage(errors.save, 'Could not save the memory')
  if (errors.undo) return agentErrorMessage(errors.undo, 'Could not undo the change')
  if (errors.clear) return agentErrorMessage(errors.clear, 'Could not clear the list of changes')
  if (errors.load) return agentErrorMessage(errors.load, 'Could not load the memory')
  return null
}

interface NotesFieldProps {
  memory: BotMemory | undefined
  value: string
  onChange: (value: string) => void
}

function NotesField({ memory, value, onChange }: NotesFieldProps) {
  const id = useId()
  return (
    <div className="space-y-1.5">
      <div className="flex items-baseline justify-between gap-2">
        <Label htmlFor={id}>Notes</Label>
        {memory && (
          <span
            className={cn(
              'text-[11px] text-muted-foreground',
              memoryNearlyFull(memory) && 'text-amber-700 dark:text-amber-400'
            )}
          >
            {memoryUsage(memory)}
          </span>
        )}
      </div>
      <Textarea
        id={id}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        rows={14}
        className="font-mono text-xs"
        placeholder="Nothing yet. Ask the bot to remember something, or write a fact here, one per line."
      />
      {memory !== undefined && memory.archived > 0 && (
        <p className="text-[11px] text-muted-foreground">
          {memory.archived} older {memory.archived === 1 ? 'entry' : 'entries'} moved out to make
          room. Only a search of its memory reads them.
        </p>
      )}
    </div>
  )
}

interface ForgottenListProps {
  phrases: string[]
  disabled: boolean
  onDrop: (phrase: string) => void
}

function ForgottenList({ phrases, disabled, onDrop }: ForgottenListProps) {
  if (phrases.length === 0) return null
  return (
    <section aria-label="Forgotten" className="space-y-1.5">
      <h3 className="text-sm font-medium">Forgotten</h3>
      <p className="text-[11px] text-muted-foreground">
        A search of past chats leaves out every passage that names one of these. The chats it was
        said in still hold it, and so does the summary of a long one: delete a chat to remove it
        there.
      </p>
      <ul className="flex flex-wrap gap-1.5">
        {phrases.map((phrase) => (
          <li
            key={phrase}
            className="flex items-center gap-1 rounded-md border border-border py-0.5 pr-0.5 pl-2 text-xs"
          >
            <span className="break-all">{phrase}</span>
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              className="size-5"
              onClick={() => onDrop(phrase)}
              disabled={disabled}
              aria-label={`Stop forgetting ${phrase}`}
              title={disabled ? 'Save or discard your edit first' : 'Stop forgetting'}
            >
              <X className="h-3 w-3" aria-hidden />
            </Button>
          </li>
        ))}
      </ul>
    </section>
  )
}

function FailureLine({ message }: { message: string | null }) {
  if (!message) return null
  return (
    <p className="flex items-start gap-1.5 text-sm leading-relaxed text-destructive">
      <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
      <span>{message}</span>
    </p>
  )
}

interface ConflictNoticeProps {
  open: boolean
  name: string
  saving: boolean
  onReload: () => void
  onOverwrite: () => void
}

function ConflictNotice({ open, name, saving, onReload, onOverwrite }: ConflictNoticeProps) {
  if (!open) return null
  return (
    <div className="space-y-2 rounded-lg border border-amber-500/40 p-3" role="alert">
      <p className="text-sm">{name} changed its memory while you were editing.</p>
      <div className="flex gap-2">
        <Button type="button" size="sm" variant="outline" onClick={onReload}>
          Reload
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={onOverwrite} disabled={saving}>
          Overwrite with mine
        </Button>
      </div>
    </div>
  )
}

/** Desktop: on the web a forgotten entry stays in the list of changes for good. */
function ClearChanges({ disabled, onClear }: { disabled: boolean; onClear: () => void }) {
  return (
    <div className="flex items-start gap-2">
      <p className="min-w-0 flex-1 text-[11px] text-muted-foreground">
        Undo needs the text each change had before it, so this list keeps it, forgotten entries
        included, until you clear it.
      </p>
      <AlertDialog>
        <AlertDialogTrigger asChild>
          <Button type="button" size="sm" variant="ghost" disabled={disabled}>
            Clear this list
          </Button>
        </AlertDialogTrigger>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Clear the list of changes?</AlertDialogTitle>
            <AlertDialogDescription>
              The notes stay as they are. The changes made so far can no longer be undone.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction onClick={onClear}>Clear the list</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  )
}

interface ChangesListProps {
  /** Undefined while loading. */
  changes: BotMemoryChange[] | undefined
  /** The memory's current revision: only the change that made it can be undone. */
  revision: number | undefined
  dirty: boolean
  undoing: boolean
  onUndo: (change: BotMemoryChange) => void
}

function ChangesList({ changes, revision, dirty, undoing, onUndo }: ChangesListProps) {
  if (changes === undefined) return <Skeleton className="h-10 w-full" />
  if (changes.length === 0) {
    return <p className="text-[11px] text-muted-foreground">No changes yet.</p>
  }
  return (
    <ul className="space-y-1.5">
      {changes.map((change) => (
        <li key={change.id} className="flex items-start gap-2 text-xs">
          <div className="min-w-0 flex-1">
            <p className="break-words">{change.summary}</p>
            <p className="text-[11px] text-muted-foreground">
              {changeActor(change)}, {formatRelative(change.at)}
            </p>
          </div>
          {change.revision === revision && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => onUndo(change)}
              disabled={dirty || undoing}
              title={dirty ? 'Save or discard your edit first' : undefined}
            >
              <Undo2 className="h-3.5 w-3.5" aria-hidden />
              Undo
            </Button>
          )}
        </li>
      ))}
    </ul>
  )
}
