import { fireEvent, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReportChannel } from '@/api/agent'
import type {
  Routine,
  RoutineSchedule,
  RoutineScheduleWords,
  RoutineValues,
  SchedulePreview,
} from '@/api/agentRoutines'
import { axe } from '@/test/a11y-utils'
import { EVERY_MARKET_MINUTE, routine, WEEKDAYS_PREVIEW } from '@/test/automationFixtures'
import { refusal } from '@/test/botFixtures'
import { renderWithQuery } from '@/test/queryRender'
import { AutomationEditor } from './AutomationEditor'

const server = vi.hoisted(() => ({
  preview: null as SchedulePreview | null,
  previewRefuse: null as string | null,
  previewed: [] as Array<Partial<RoutineSchedule> | RoutineScheduleWords>,
  channels: Promise.resolve([]) as Promise<ReportChannel[]>,
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listReportChannels: () => server.channels,
}))

vi.mock('@/api/agentRoutines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentRoutines')>()),
  previewSchedule: async (schedule: Partial<RoutineSchedule> | RoutineScheduleWords) => {
    server.previewed.push(schedule)
    if (server.previewRefuse) throw refusal(server.previewRefuse)
    return server.preview ?? WEEKDAYS_PREVIEW
  },
}))

function renderEditor(stored: Routine | null = null) {
  const onSave = vi.fn<(values: RoutineValues, onError: (message: string) => void) => void>()
  const onClose = vi.fn()
  renderWithQuery(
    <AutomationEditor
      routine={stored}
      botName="Options desk"
      holdsAFile={false}
      saving={false}
      onSave={onSave}
      onClose={onClose}
    />
  )
  return { onSave, onClose }
}

async function choose(label: string, option: string) {
  const user = userEvent.setup()
  await user.click(screen.getByRole('combobox', { name: label }))
  await user.click(await screen.findByRole('option', { name: option }))
}

beforeEach(() => {
  server.preview = null
  server.previewRefuse = null
  server.previewed = []
  server.channels = Promise.resolve([])
})

describe('AutomationEditor', () => {
  it('makes a monthly automation on the last day of each month', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()

    await user.type(screen.getByLabelText('Name'), 'Month end')
    await user.type(screen.getByLabelText('What to do each run'), 'Review my holdings')
    await choose('Repeats', 'Monthly')
    await choose('Day of the month', 'Last day')
    fireEvent.change(screen.getByLabelText('Time'), { target: { value: '15:30' } })
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      name: 'Month end',
      task: 'Review my holdings',
      trigger: 'schedule',
      schedule: { kind: 'cron', cron: '30 15 L * *', trading_days: true },
      ai_runs_per_day: 24,
    })
  })

  it('keeps the exact schedule when only the name changes', async () => {
    const user = userEvent.setup()
    const cron = routine(1, {
      schedule: {
        kind: 'cron',
        at: '',
        days: '',
        every_minutes: 0,
        until: '',
        trading_days: true,
        cron: '*/15 9-15 * * MON-FRI',
        repeat: 4,
      },
    })
    const { onSave } = renderEditor(cron)

    const name = screen.getByLabelText('Name')
    await user.clear(name)
    await user.type(name, 'Tape')
    await user.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave.mock.calls[0]?.[0]).toEqual({ name: 'Tape' })
  })

  it('closes without a change when nothing was changed', async () => {
    const user = userEvent.setup()
    const { onSave, onClose } = renderEditor(routine(1))

    await user.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave).not.toHaveBeenCalled()
    expect(onClose).toHaveBeenCalled()
  })

  it('previews the next three runs, and warns before saving a schedule past its limit', async () => {
    server.preview = EVERY_MARKET_MINUTE
    renderEditor()

    await choose('Repeats', 'Every N minutes')

    const shown = await screen.findByRole('status', { name: 'When it runs' })
    expect(shown).toHaveTextContent(EVERY_MARKET_MINUTE.described)
    expect(within(shown).getAllByRole('listitem')).toHaveLength(3)
    expect(shown).toHaveTextContent('Comes due up to 376 times a day.')
    expect(
      screen.getByText(
        'It comes due up to 376 times a day, more than its limit of 24 AI runs a day, so runs past the limit are skipped. Choose fewer runs, or a higher limit below.'
      )
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Raise/ })).toBeNull()
    expect(screen.getByLabelText('AI runs a day, at most')).toHaveValue(24)
  })

  it('says plainly why the server cannot read a schedule', async () => {
    server.previewRefuse = 'That time has passed: choose one ahead.'
    renderEditor()

    await choose('Repeats', 'One time')

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'That time has passed: choose one ahead.'
    )
  })

  it('sends a custom phrase as typed with its repeat count', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()
    await user.type(screen.getByLabelText('Name'), 'Tape')
    await user.type(screen.getByLabelText('What to do each run'), 'Read the tape')

    await choose('Repeats', 'Custom')
    await user.type(screen.getByLabelText('When, in words or cron'), 'every 15m')
    const repeat = screen.getByLabelText('Stop after this many runs')
    await user.clear(repeat)
    await user.type(repeat, '5')
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0].schedule).toEqual({
      text: 'every 15m',
      trading_days: true,
      repeat: 5,
    })
  })

  it('makes an automation that an order starts, and says whose orders never do', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()

    await user.type(screen.getByLabelText('Name'), 'Fills')
    await user.type(screen.getByLabelText('What to do each run'), 'Say what filled')
    await user.click(screen.getByRole('tab', { name: 'Event' }))
    expect(screen.queryByLabelText('Repeats')).not.toBeInTheDocument()
    await choose('When', 'An order of yours fills')
    expect(screen.getByText(/never one that a bot places\.$/)).toBeInTheDocument()
    await user.type(screen.getByLabelText('Only for this symbol'), 'sbin')
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      trigger: 'event',
      event: { on: 'order_filled', symbol: 'SBIN' },
    })
    expect(onSave.mock.calls[0]?.[0]).not.toHaveProperty('schedule')
  })

  it('makes an automation that a webhook starts, and says whose words its bot obeys', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()

    await user.type(screen.getByLabelText('Name'), 'Alerts')
    await user.type(screen.getByLabelText('What to do each run'), 'Read the alert')
    await user.click(screen.getByRole('tab', { name: 'Webhook' }))
    expect(screen.queryByLabelText('Repeats')).not.toBeInTheDocument()
    expect(screen.getByText(/^Its address is shown once you add it\./)).toHaveTextContent(
      'the instructions above are always yours'
    )
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0]).toMatchObject({ trigger: 'webhook' })
    expect(onSave.mock.calls[0]?.[0]).not.toHaveProperty('schedule')
    expect(onSave.mock.calls[0]?.[0]).not.toHaveProperty('event')
  })

  it('makes a page watch on a schedule, counting only the runs that wake the bot', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()

    const kinds = within(screen.getByRole('radiogroup', { name: 'What runs' }))
    expect(kinds.getAllByRole('radio').map((kind) => kind.getAttribute('value'))).toEqual([
      'code',
      'ai',
      'check',
    ])
    expect(kinds.getByRole('radio', { name: 'AI' })).toBeChecked()
    await user.click(kinds.getByRole('radio', { name: 'Check then AI' }))
    expect(screen.queryByRole('tablist', { name: 'Started by' })).toBeNull()
    expect(screen.getByText(/Only runs where the check wakes the bot count/)).toBeInTheDocument()
    expect(screen.getByText(/Each read is one of today's web calls/)).toBeInTheDocument()
    await user.type(screen.getByLabelText('Name'), 'Notices')
    await user.type(
      screen.getByLabelText('What the bot does when the check wakes it'),
      'Tell me if it matters'
    )
    await user.type(screen.getByLabelText('Page to watch'), 'https://example.com/notices')
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      kind: 'check',
      trigger: 'schedule',
      check: { type: 'url', url: 'https://example.com/notices' },
      task: 'Tell me if it matters',
    })
  })

  it('has no accessibility findings, whatever starts it', async () => {
    const user = userEvent.setup()
    renderEditor()

    for (const trigger of ['Event', 'Webhook', 'Schedule']) {
      await user.click(screen.getByRole('tab', { name: trigger }))
      expect(await axe(document.body)).toHaveNoViolations()
    }
    await user.click(screen.getByRole('radio', { name: 'Check then AI' }))
    expect(await axe(document.body)).toHaveNoViolations()
    await user.click(screen.getByRole('tab', { name: 'Run code' }))
    expect(await axe(document.body)).toHaveNoViolations()
    await user.click(screen.getByRole('radio', { name: 'Code' }))
    expect(await axe(document.body)).toHaveNoViolations()
  })

  it('says the alert channels are being read rather than asking to set one up', async () => {
    let answer: (channels: ReportChannel[]) => void = () => {}
    server.channels = new Promise((resolve) => {
      answer = resolve
    })
    renderEditor()

    expect(screen.getByText('Reading which alert channels are set up')).toBeInTheDocument()
    expect(screen.queryByText(/Set up Telegram/)).toBeNull()

    answer([])

    expect(await screen.findByText(/Set up Telegram/)).toBeInTheDocument()
    expect(screen.queryByText('Reading which alert channels are set up')).toBeNull()
  })

  it('offers the channels set up now and one chosen before, and sends what is ticked', async () => {
    const user = userEvent.setup()
    server.channels = Promise.resolve(['telegram'])
    const { onSave } = renderEditor(
      routine(1, { options: { web_search: true, trading_enabled: false, send_to: ['slack'] } })
    )

    await user.click(await screen.findByLabelText('Also send to Telegram'))
    expect(screen.getByLabelText('Also send to Slack')).toBeChecked()
    expect(screen.getByText('Slack is not set up now, so nothing reaches it.')).toBeInTheDocument()
    expect(screen.queryByLabelText('Also send to WhatsApp')).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Save' }))

    expect(onSave.mock.calls[0]?.[0]).toEqual({
      options: {
        web_search: true,
        trading_enabled: false,
        report_to: 'main',
        send_to: ['telegram', 'slack'],
      },
    })
  })

  it('says on the page that every order of a run waits for approval, and sends the switch', async () => {
    const user = userEvent.setup()
    const { onSave } = renderEditor()
    await user.type(screen.getByLabelText('Name'), 'Hedge')
    await user.type(screen.getByLabelText('What to do each run'), 'Suggest a hedge')

    const offers = screen.getByLabelText('May offer orders')
    expect(offers).not.toBeChecked()
    expect(screen.getByText(/Every order still waits for you to approve it/)).toBeInTheDocument()
    expect(screen.queryByLabelText('May trade on its own')).toBeNull()
    await user.click(offers)
    await user.click(screen.getByRole('button', { name: 'Add automation' }))

    expect(onSave.mock.calls[0]?.[0].options).toEqual({
      web_search: true,
      trading_enabled: true,
      report_to: 'main',
      send_to: [],
    })
  })
})
