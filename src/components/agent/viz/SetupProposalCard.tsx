// Desktop-only: what a new bot proposes to be, for the trader to save. The
// web's bot writes its own profile in its setup chat; here nothing it writes
// is saved until the trader saves it on this card.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Sparkles } from 'lucide-react'
import { useId, useMemo, useState } from 'react'
import { agentErrorMessage, agentQueryKeys, listBots } from '@/api/agent'
import {
  answerSetup,
  getSetup,
  type SetupAnswer,
  type SetupPart,
  type SetupParts,
  type SetupProposal,
  type SetupValue,
  setupQueryKey,
} from '@/api/agentSetup'
import { Button } from '@/components/ui/button'
import { isBlank, PART_LABELS, partsIn, proposalOf } from '@/lib/agent/setupProposal'
import { cn } from '@/lib/utils'
import { PartFields, PartText, type ToolNames } from './SetupPartFields'

const NOT_SAVED = 'This part was not saved. Try again.'
const NEWER =
  'The bot has made a newer proposal in this chat, so nothing more can be saved from this one.'
const GONE = 'This proposal is no longer kept, so nothing more can be saved from it.'

interface Pressed {
  part: SetupPart
  /** Null leaves the part out. */
  value: SetupValue | null
}

/** A part the server did not take, and why, in its words. */
interface Refused {
  part: SetupPart
  why: string
}

/** What the trader has answered of a proposal, and how they answer more of it. */
function useSetupAnswers(conversation: number, proposal: SetupProposal) {
  const client = useQueryClient()
  const queryKey = setupQueryKey(conversation)
  const newest = useQuery({ queryKey, queryFn: () => getSetup(conversation) })
  const [refused, setRefused] = useState<Refused | null>(null)
  const press = useMutation({
    // In turn, and no further than the first one refused: the trader reads why.
    mutationFn: async (pressed: Pressed[]) => {
      setRefused(null)
      for (const { part, value } of pressed) {
        try {
          client.setQueryData(queryKey, await answerSetup(conversation, proposal.id, part, value))
        } catch (cause) {
          setRefused({ part, why: agentErrorMessage(cause, NOT_SAVED) })
          return
        }
      }
    },
    onSettled: () => client.invalidateQueries({ queryKey: agentQueryKeys.bots() }),
  })
  const current = newest.data?.id === proposal.id ? newest.data : null
  return {
    answers: current?.answers ?? {},
    /** The card still waits for the trader, as far as the page has read. */
    open: current !== null && !press.isPending,
    /** Why it waits no longer; null while it does, or while that is not known. */
    over: newest.data === undefined || current ? null : newest.data === null ? GONE : NEWER,
    unread: newest.isError && newest.data === undefined,
    readAgain: () => void newest.refetch(),
    refused,
    press: press.mutate,
  }
}

function useToolNames(wanted: boolean): ToolNames {
  const { data } = useQuery({
    queryKey: agentQueryKeys.bots(),
    queryFn: listBots,
    staleTime: 30_000,
    enabled: wanted,
  })
  return useMemo(
    () => new Map(data?.toolkits.map((tool) => [tool.key, tool.description])),
    [data?.toolkits]
  )
}

interface PartRowProps {
  part: SetupPart
  /** The part as it was proposed. */
  proposed: SetupValue
  /** As the trader is changing it; undefined while they are not. */
  draft: SetupValue | undefined
  answer: SetupAnswer | undefined
  has: string[]
  names: ToolNames
  open: boolean
  refused: string | null
  onDraft: (value: SetupValue | undefined) => void
  onPress: (value: SetupValue | null) => void
}

function PartRow({
  part,
  proposed,
  draft,
  answer,
  has,
  names,
  open,
  refused,
  onDraft,
  onPress,
}: PartRowProps) {
  const label = PART_LABELS[part]
  const titleId = useId()
  const saved = typeof answer === 'object' ? answer.saved : null
  const value = draft ?? proposed
  const changing = draft !== undefined && answer === undefined
  return (
    <section aria-labelledby={titleId} className="space-y-2 border-t border-line pt-3">
      <div className="flex items-baseline justify-between gap-2">
        <h3 id={titleId} className="text-xs font-medium text-text-2">
          {label}
        </h3>
        {answer !== undefined ? (
          <span role="status" className="text-xs font-medium text-text-2">
            {saved === null ? 'Left out' : 'Saved'}
          </span>
        ) : null}
      </div>
      {changing ? (
        <PartFields part={part} value={value} has={has} names={names} onChange={onDraft} />
      ) : (
        <PartText value={saved ?? proposed} has={has} names={names} />
      )}
      {refused ? (
        <p role="alert" className="text-xs text-destructive">
          {refused}
        </p>
      ) : null}
      {answer === undefined ? (
        <div className="flex flex-wrap gap-1.5">
          <Button
            type="button"
            size="sm"
            aria-describedby={titleId}
            disabled={!open || isBlank(value)}
            onClick={() => onPress(value)}
            className="pointer-coarse:min-h-11"
          >
            Save
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            aria-describedby={titleId}
            disabled={!open}
            onClick={() => onDraft(changing ? undefined : proposed)}
            className="pointer-coarse:min-h-11"
          >
            {changing ? 'Undo my changes' : 'Change'}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            aria-describedby={titleId}
            disabled={!open}
            onClick={() => onPress(null)}
            className="pointer-coarse:min-h-11"
          >
            Leave out
          </Button>
        </div>
      ) : null}
    </section>
  )
}

interface SetupProposalCardProps {
  spec: Record<string, unknown>
  className?: string
}

export function SetupProposalCard({ spec, className }: SetupProposalCardProps) {
  const card = useMemo(() => proposalOf(spec), [spec])
  if (!card) return null
  return <Proposal {...card} className={className} />
}

function Proposal({
  conversation,
  proposal,
  className,
}: {
  conversation: number
  proposal: SetupProposal
  className?: string
}) {
  const titleId = useId()
  const [drafts, setDrafts] = useState<SetupParts>({})
  const { answers, open, over, unread, readAgain, refused, press } = useSetupAnswers(
    conversation,
    proposal
  )
  const names = useToolNames(proposal.parts.tools !== undefined)
  const parts = partsIn(proposal.parts)
  const waiting = parts.filter((part) => answers[part] === undefined)
  const onCard = (part: SetupPart) => (drafts[part] ?? proposal.parts[part]) as SetupValue
  const saveAll = () => press(waiting.map((part) => ({ part, value: onCard(part) })))

  return (
    <section
      aria-labelledby={titleId}
      className={cn(
        'w-full max-w-xl space-y-3 rounded-md border border-line bg-raised p-3 text-left [--tw-border-style:var(--rule-style)]',
        className
      )}
    >
      <div className="space-y-1">
        <h2
          id={titleId}
          className="flex items-center gap-1.5 text-sm font-medium text-foreground wrap-anywhere"
        >
          <Sparkles className="h-3.5 w-3.5 shrink-0 text-text-3" aria-hidden />
          How {proposal.bot} would set itself up
        </h2>
        <p className="text-xs leading-relaxed text-text-2">
          Nothing is saved until you save it. Save each part as it stands, change it first, or leave
          it out. Orders and trading are never part of this.
        </p>
      </div>
      {proposal.reason ? (
        <p className="rounded-md border border-amber-500/40 bg-amber-500/5 p-2 text-xs leading-relaxed text-amber-900 dark:text-amber-200">
          {proposal.reason} Read each part before you save it.
        </p>
      ) : null}
      {parts.map((part) => (
        <PartRow
          key={part}
          part={part}
          proposed={proposal.parts[part] as SetupValue}
          draft={drafts[part]}
          answer={answers[part]}
          has={proposal.has}
          names={names}
          open={open}
          refused={refused?.part === part ? refused.why : null}
          onDraft={(value) => setDrafts((all) => ({ ...all, [part]: value }))}
          onPress={(value) => press([{ part, value }])}
        />
      ))}
      {over ? (
        <p role="status" className="border-t border-line pt-3 text-xs text-text-2">
          {over}
        </p>
      ) : null}
      {unread ? (
        <div role="alert" className="flex flex-wrap items-center gap-2 border-t border-line pt-3">
          <p className="text-xs text-destructive">
            OpenAlgo could not read what is saved of this already.
          </p>
          <Button type="button" size="sm" variant="outline" onClick={readAgain}>
            Try again
          </Button>
        </div>
      ) : null}
      {waiting.length > 1 && !over ? (
        <div className="border-t border-line pt-3">
          <Button
            type="button"
            size="sm"
            disabled={!open || waiting.some((part) => isBlank(onCard(part)))}
            onClick={saveAll}
            className="pointer-coarse:min-h-11"
          >
            Save all {waiting.length} parts
          </Button>
        </div>
      ) : null}
    </section>
  )
}
