/** The dialogs the agent page asks with before a bot is made, moved, archived or deleted. */

import { useMutation, useQueryClient } from '@tanstack/react-query'
import {
  agentErrorMessage,
  agentQueryKeys,
  type Bot,
  type BotListing,
  createBot,
} from '@/api/agent'
import { freshName } from '@/lib/agent/botNames'
import { builtinOf } from '@/lib/agent/builtinBot'
import { freeColor } from '@/lib/agent/mascot/palette'
import type { MemoryBot } from '@/lib/agent/memory'
import { ArchiveBotDialog } from './ArchiveBotDialog'
import { CreateBotDialog } from './bot-panel/CreateBotDialog'
import { DeleteBotDialog } from './DeleteBotDialog'
import { ExportBotDialog } from './ExportBotDialog'
import { ImportBotDialog } from './ImportBotDialog'

/** What is being asked about the bots. */
export type BotQuestion =
  | { ask: 'create' }
  | { ask: 'import'; file: File }
  | { ask: 'export'; bot: MemoryBot }
  | { ask: 'archive' | 'delete'; bot: Bot }

interface BotDialogsProps {
  question: BotQuestion | null
  listing: BotListing | undefined
  onClose: () => void
  /** Asks another question in place of this one. */
  onAsk: (question: BotQuestion) => void
  onCreated: (bot: Bot) => void
  onArchived: (id: number) => void
  onDeleted: (id: number) => void
}

const NO_BOTS: readonly Bot[] = []

export function BotDialogs({
  question,
  listing,
  onClose,
  onAsk,
  onCreated,
  onArchived,
  onDeleted,
}: BotDialogsProps) {
  const queryClient = useQueryClient()
  const bots = listing?.bots ?? NO_BOTS
  const create = useMutation({
    mutationFn: createBot,
    onSuccess: (created) => {
      queryClient.setQueryData<BotListing>(agentQueryKeys.bots(), (current) =>
        current ? { ...current, bots: [...current.bots, created] } : current
      )
      onClose()
      onCreated(created)
      void queryClient.invalidateQueries({ queryKey: agentQueryKeys.bots(), exact: true })
    },
  })
  /** Opens the first bot an import made, once the list has it. With none, the dialog stays on what came in. */
  const openImported = async (id: number | null) => {
    await queryClient.refetchQueries({ queryKey: agentQueryKeys.bots(), exact: true })
    const now = queryClient.getQueryData<BotListing>(agentQueryKeys.bots())
    const made = now?.bots.find((bot) => bot.id === id)
    if (!made) return
    onClose()
    onCreated(made)
  }
  return (
    <>
      <CreateBotDialog
        open={question?.ask === 'create'}
        onOpenChange={(open) => {
          if (open) return
          create.reset()
          onClose()
        }}
        suggestedName={freshName(bots.map((bot) => bot.name))}
        suggestedColor={freeColor(bots.map((bot) => bot.color))}
        creating={create.isPending}
        error={create.error ? agentErrorMessage(create.error, 'Could not create a bot') : null}
        onCreate={(values) => create.mutate(values)}
        onImportFile={(file) => {
          create.reset()
          onAsk({ ask: 'import', file })
        }}
      />
      <ExportBotDialog bot={question?.ask === 'export' ? question.bot : null} onClose={onClose} />
      <ImportBotDialog
        file={question?.ask === 'import' ? question.file : null}
        onClose={onClose}
        onImported={(id) => void openImported(id)}
      />
      <ArchiveBotDialog
        bot={question?.ask === 'archive' ? question.bot : null}
        onClose={onClose}
        onArchived={onArchived}
      />
      <DeleteBotDialog
        bot={question?.ask === 'delete' ? question.bot : null}
        builtinName={builtinOf(listing).name}
        onClose={onClose}
        onDeleted={onDeleted}
      />
    </>
  )
}
