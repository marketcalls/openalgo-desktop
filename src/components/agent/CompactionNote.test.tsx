import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { compactionMessage, createAgentMessage } from '@/lib/agent/useAgentStream'
import { render, screen } from '@/test/test-utils'
import {
  COMPACTION_HINT,
  COMPACTION_TITLE,
  FRESH_START_HINT,
  FRESH_START_TITLE,
  UNDO_FRESH_START,
} from './CompactionNote'
import { Message } from './Message'

const SUMMARY = 'The operator asked for one lot of NIFTY25DECFUT at 24100; order 42 filled.'

describe('the summary divider', () => {
  it('opens to the summary the agent continues from', async () => {
    const user = userEvent.setup()
    render(<Message message={compactionMessage(9, 'auto', SUMMARY)} />)

    expect(screen.queryByText(SUMMARY)).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: COMPACTION_TITLE }))

    expect(screen.getByText(COMPACTION_HINT)).toBeInTheDocument()
    expect(screen.getByText(SUMMARY)).toBeInTheDocument()
  })
})

describe('the fresh start divider', () => {
  it('says the bot no longer reads above it, and opens to nothing', () => {
    render(<Message message={compactionMessage(9, 'fresh', '')} />)

    const divider = screen.getByTestId('fresh-start-divider')
    expect(divider).toHaveTextContent(`${FRESH_START_TITLE} · ${FRESH_START_HINT}`)
    expect(screen.queryByRole('button')).toBeNull()
    expect(screen.queryByTestId('compaction-divider')).toBeNull()
  })

  it('offers Undo where the chat offers it', async () => {
    const onUndo = vi.fn()
    render(<Message message={compactionMessage(9, 'fresh', '')} onUndoFreshStart={onUndo} />)

    await userEvent.click(screen.getByRole('button', { name: UNDO_FRESH_START }))

    expect(onUndo).toHaveBeenCalledWith('stored-9')
  })
})

describe('the quick model note', () => {
  it('names the quick model under an answer it gave', () => {
    render(
      <Message
        message={createAgentMessage('assistant', 'Answered.', { quickModel: 'Claude Haiku 5.5' })}
      />
    )

    expect(screen.getByTestId('quick-model-note')).toHaveTextContent(
      'Answered by the quick model, Claude Haiku 5.5'
    )
  })

  it('stays out of an answer from the chosen model', () => {
    render(<Message message={createAgentMessage('assistant', 'Answered.')} />)

    expect(screen.queryByTestId('quick-model-note')).not.toBeInTheDocument()
  })
})
