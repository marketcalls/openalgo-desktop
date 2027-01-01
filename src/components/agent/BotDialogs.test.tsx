import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { agentQueryKeys, type Bot, type BotListing } from '@/api/agent'
import { builtinBot, ownBot } from '@/test/botFixtures'
import { render, screen, userEvent, waitFor } from '@/test/test-utils'
import { botReview, transferResult, transferReview } from '@/test/transferFixtures'
import { BotDialogs, type BotQuestion } from './BotDialogs'

const MADE = ownBot(9, { name: 'Night watch' })

const state = vi.hoisted(() => ({
  made: null as number | null,
  listed: [] as Bot[],
}))

vi.mock('@/api/agentTransfer', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentTransfer')>()),
  checkImport: async () => transferReview({ bots: [botReview()] }),
  runImport: async () => {
    const result = transferResult()
    const [bot] = result.bots
    return { ...result, bots: [{ ...bot, bot_id: state.made, new: state.made !== null }] }
  },
}))

beforeEach(() => {
  state.made = 9
  state.listed = [MADE]
})

function Dialogs({ onCreated }: { onCreated: (bot: Bot) => void }) {
  const [question, setQuestion] = useState<BotQuestion | null>({ ask: 'create' })
  return (
    <BotDialogs
      question={question}
      listing={undefined}
      onClose={() => setQuestion(null)}
      onAsk={setQuestion}
      onCreated={onCreated}
      onArchived={vi.fn()}
      onDeleted={vi.fn()}
    />
  )
}

async function importAFile(onCreated: (bot: Bot) => void) {
  const user = userEvent.setup()
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  client.setQueryDefaults(agentQueryKeys.bots(), {
    queryFn: async () => ({ builtin: builtinBot(), bots: state.listed }) as unknown as BotListing,
  })
  await client.prefetchQuery({ queryKey: agentQueryKeys.bots() })
  render(
    <QueryClientProvider client={client}>
      <Dialogs onCreated={onCreated} />
    </QueryClientProvider>
  )
  const file = new File(['PK'], 'night-watch.zip', { type: 'application/zip' })
  await user.upload(screen.getByLabelText('Bot file'), file)
  await user.click(await screen.findByRole('button', { name: 'Import' }))
}

describe('BotDialogs', () => {
  it('imports a file in place of making a bot, and opens the bot it made', async () => {
    const onCreated = vi.fn()
    await importAFile(onCreated)

    await waitFor(() => expect(onCreated).toHaveBeenCalledWith(MADE))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('stays on what came in when the file made no bot', async () => {
    state.made = null
    const onCreated = vi.fn()
    await importAFile(onCreated)

    expect(await screen.findByText(/^Imported from/)).toBeInTheDocument()
    expect(onCreated).not.toHaveBeenCalled()
  })
})
