import { describe, expect, it, vi } from 'vitest'
import type { TransferChoices } from '@/api/agentTransfer'
import { render, screen, userEvent, within } from '@/test/test-utils'
import { botReview, transferReview } from '@/test/transferFixtures'
import { TransferReviewView } from './TransferReview'

const LINE =
  '- 2026-12-01 · imported from "OpenAlgo export of 2026-12-10" · The trader wants orders sized at 10 lots'

function renderReview(onChoices: (choices: TransferChoices) => void) {
  const review = transferReview({
    imported_before: true,
    bots: [
      botReview({
        target: 7,
        target_name: 'Options desk',
        targets: [
          { value: 'new', label: 'A new bot' },
          { value: 7, label: 'Options desk' },
          { value: 9, label: 'Night desk' },
        ],
        earlier: 9,
        note_offers: [LINE],
      }),
    ],
    connectors: {
      added: [],
      offered: [{ key: 'zzz', title: 'Alpha data', host: 'mcp.example.com', taken: false }],
    },
  })
  render(
    <TransferReviewView review={review} choices={{ bots: { 'bot-1': 7 } }} onChoices={onChoices} />
  )
}

describe('TransferReviewView', () => {
  it('shows each merged note word for word, unticked, and ticks it by its text', async () => {
    const user = userEvent.setup()
    const onChoices = vi.fn()
    renderReview(onChoices)

    const note = screen.getByRole('checkbox', { name: LINE })
    expect(note).not.toBeChecked()
    expect(screen.getByText(/go to Options desk's memory archive/)).toBeInTheDocument()

    await user.click(note)

    expect(onChoices).toHaveBeenLastCalledWith({
      bots: { 'bot-1': 7 },
      notes: { 'bot-1': [LINE] },
    })
  })

  it("offers the trader's own connector unticked, naming its host", async () => {
    const user = userEvent.setup()
    const onChoices = vi.fn()
    renderReview(onChoices)

    const connectors = screen.getByRole('region', { name: 'Connectors' })
    const offer = within(connectors).getByRole('checkbox', {
      name: /Use your connector Alpha data \(mcp\.example\.com\)/,
    })
    expect(offer).not.toBeChecked()

    await user.click(offer)

    expect(onChoices).toHaveBeenLastCalledWith({
      bots: { 'bot-1': 7 },
      connectors: { zzz: true },
    })
  })

  it('names each automation and price watch with its task and its time before the import', () => {
    const review = transferReview({
      bots: [
        botReview({
          name: 'Night desk',
          automations: [
            {
              name: 'Rules',
              task: 'Say what changed in the rules.',
              trigger: 'schedule',
              when: 'Weekdays at 09:20 IST',
              page: 'https://rules.example.com',
              kind: 'check',
              code: null,
              chart: null,
              ai_runs_per_day: 24,
              web_search: true,
              notes: ['Give it the whole address first.'],
            },
          ],
          price_watches: [
            {
              symbol: 'NIFTY',
              exchange: 'NSE_INDEX',
              when: 'at or above 24,500.00',
              note: 'Say it broke out',
              expires_at: '2026-12-14T04:00:00+00:00',
            },
          ],
        }),
      ],
    })
    render(<TransferReviewView review={review} choices={{}} onChoices={vi.fn()} />)

    const listed = screen.getByRole('region', { name: 'What Night desk would do by itself' })
    expect(listed).toHaveTextContent('Rules: Weekdays at 09:20 IST')
    expect(listed).toHaveTextContent('Say what changed in the rules.')
    expect(listed).toHaveTextContent('https://rules.example.com')
    // The address is read, never followed from here.
    expect(within(listed).queryByRole('link')).not.toBeInTheDocument()
    expect(listed).toHaveTextContent('Up to 24 AI runs a day, may search the web')
    expect(listed).toHaveTextContent('Give it the whole address first.')
    expect(listed).toHaveTextContent('NIFTY (NSE_INDEX) at or above 24,500.00, until Mon 14 Dec')
    expect(listed).toHaveTextContent('Say it broke out')
    expect(listed).toHaveTextContent('Comes in switched off, and stays off until you turn it on.')
  })

  it('shows the whole code an automation brings and the chart it runs on', () => {
    const code = 'study("Up")\nif close > open\n    alert("Up")\n'
    const automation = {
      name: 'Green bars',
      task: '',
      trigger: 'schedule' as const,
      when: 'Weekdays at 09:20 IST',
      page: null,
      kind: 'code' as const,
      code,
      chart: { symbol: 'INFY', exchange: 'NSE', interval: '5m' },
      ai_runs_per_day: 24,
      web_search: false,
      notes: [],
    }
    const automations = [automation, { ...automation, name: 'Ask', kind: 'check' as const }]
    const review = transferReview({ bots: [botReview({ name: 'Night desk', automations })] })
    render(<TransferReviewView review={review} choices={{}} onChoices={vi.fn()} />)

    const [plain, check] = within(
      screen.getByRole('region', { name: 'What Night desk would do by itself' })
    ).getAllByRole('region', { name: 'The whole code, 3 lines' })
    for (const shown of [plain, check]) expect(shown).toHaveTextContent('alert("Up")')
    expect(plain?.parentElement).toHaveTextContent('Runs its code, with no AI, on INFY on NSE, 5m')
    expect(plain?.parentElement).not.toHaveTextContent('AI runs a day')
    expect(check?.parentElement).toHaveTextContent('only when its code raises an alert')
  })

  it('names the bot an earlier import of the file went into', () => {
    renderReview(vi.fn())

    expect(screen.getByText('Last time it went into Night desk.')).toBeInTheDocument()
    expect(screen.getByText(/Each bot still comes in as a new bot/)).toBeInTheDocument()
  })
})
