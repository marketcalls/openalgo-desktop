import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Routine, RoutineRun, RoutineValues, SchedulePreview } from '@/api/agentRoutines'
import { axe } from '@/test/a11y-utils'
import { routine, routineRun, WEEKDAYS_PREVIEW } from '@/test/automationFixtures'
import { refusal } from '@/test/botFixtures'
import { renderWithQuery } from '@/test/queryRender'
import { AutomationEditor } from './AutomationEditor'
import { AutomationPanel } from './AutomationPanel'

const server = vi.hoisted(() => ({
  runs: [] as RoutineRun[],
  previewRefuse: null as string | null,
}))

vi.mock('@/api/agent', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agent')>()),
  listReportChannels: async () => [],
}))

vi.mock('@/api/agentRoutines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/agentRoutines')>()),
  listRoutineRuns: async () => server.runs,
  previewSchedule: async (): Promise<SchedulePreview> => {
    if (server.previewRefuse) throw refusal(server.previewRefuse)
    return WEEKDAYS_PREVIEW
  },
}))

const CODE = 'study("Up")\nif close > open\n    alert("Up")\n'
const QUIET = 'study("Up")\nplot(close, "Close")\n'
const CHART = { symbol: 'INFY', exchange: 'NSE', interval: '5m' }
const SHOWN = { code: CODE, ...CHART }

const ofCode = (values: Partial<Routine> = {}) =>
  routine(1, {
    kind: 'code',
    name: 'Closes up',
    task: '',
    code: CODE,
    chart: CHART,
    code_approved: true,
    options: { web_search: false, trading_enabled: false },
    last_run: null,
    ...values,
  })

beforeEach(() => {
  server.runs = []
  server.previewRefuse = null
})

describe('the editor of an automation made of code', () => {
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

  // "Code" is also the name of a kind, which is a radio button.
  const box = (name: string) => screen.getByRole('textbox', { name })
  const type = (name: string, value: string) => fireEvent.change(box(name), { target: { value } })
  const add = () => userEvent.click(screen.getByRole('button', { name: 'Add automation' }))
  const yes = () => screen.findByRole('button', { name: /let it run$/ })

  async function fill(code = CODE) {
    await userEvent.click(screen.getByRole('radio', { name: 'Code' }))
    type('Name', 'Closes up')
    type('Code', code)
    type('Symbol', 'infy')
  }

  it('is saved only once its whole code was read and let run', async () => {
    const { onSave } = renderEditor()
    await fill()
    await add()

    const dialog = await screen.findByRole('alertdialog', { name: 'Let this code run?' })
    expect(onSave).not.toHaveBeenCalled()
    for (const shown of [
      'Closes up',
      'INFY on NSE, 5m bars',
      '60 seconds a run',
      'What it finds on a new bar is reported to you.',
      'alert("Up")',
    ]) {
      expect(within(dialog).getByText(shown)).toBeInTheDocument()
    }
    expect(await within(dialog).findByText(WEEKDAYS_PREVIEW.described)).toBeInTheDocument()
    expect(dialog).toHaveTextContent('it places no orders')
    expect(await axe(document.body)).toHaveNoViolations()
    await waitFor(async () => expect(await yes()).toBeEnabled())
    await userEvent.click(await yes())

    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      kind: 'code',
      task: '',
      code: CODE,
      chart: CHART,
      time_limit: null,
      confirm_script: SHOWN,
      options: { web_search: false, trading_enabled: false },
    })
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('offers no order, no web search and no AI run limit, and says it places none', async () => {
    renderEditor()
    await fill()

    expect(screen.getByText(/^Its code reads price bars and nothing else/)).toBeInTheDocument()
    expect(screen.queryByLabelText('AI runs a day, at most')).toBeNull()
    expect(screen.queryByRole('switch', { name: /orders|web|trade/i })).toBeNull()
  })

  it('says why code that does not compile cannot run, and takes no yes to it', async () => {
    const { onSave } = renderEditor()
    await fill('study("Up")\nplot(nothing, "Up")\n')
    await add()

    expect(await screen.findByRole('alert')).toHaveTextContent(/^Line 2: /)
    expect(await yes()).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: 'Not now' }))
    expect(onSave).not.toHaveBeenCalled()
    expect(box('Code')).toHaveValue('study("Up")\nplot(nothing, "Up")\n')
  })

  it('takes no yes while the time it runs at cannot be read', async () => {
    server.previewRefuse = 'That time has passed: choose one ahead.'
    renderEditor()
    await fill()
    await add()

    const dialog = await screen.findByRole('alertdialog')
    expect(await within(dialog).findByText(/its schedule cannot be read/)).toBeInTheDocument()
    expect(await yes()).toBeDisabled()
  })

  it('names the event that starts it, and asks the server nothing of a schedule', async () => {
    server.previewRefuse = 'never asked'
    renderEditor()
    await fill()
    await userEvent.click(screen.getByRole('tab', { name: 'Event' }))
    type('Only for this symbol', 'sbin')
    await add()

    const dialog = await screen.findByRole('alertdialog')
    expect(
      within(dialog).getByText('It runs each time an order of yours is rejected, for SBIN only.')
    ).toBeInTheDocument()
    await waitFor(async () => expect(await yes()).toBeEnabled())
  })

  it('a check that runs code must be able to raise an alert', async () => {
    const { onSave } = renderEditor()
    await userEvent.click(screen.getByRole('radio', { name: 'Check then AI' }))
    await userEvent.click(screen.getByRole('tab', { name: 'Run code' }))
    expect(screen.queryByLabelText('Page to watch')).toBeNull()
    type('Name', 'Ask me')
    type('What the bot does when the check wakes it', 'Look at my positions')
    type('Code', QUIET)
    type('Symbol', 'INFY')
    await add()
    expect(await screen.findByText(/It has no alert\(\)/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Not now' }))

    type('Code', CODE)
    await add()
    expect(await screen.findByText('An alert of it on a new bar wakes the bot.')).toBeVisible()
    await waitFor(async () => expect(await yes()).toBeEnabled())
    await userEvent.click(await yes())
    expect(onSave.mock.calls[0]?.[0]).toMatchObject({
      kind: 'check',
      check: { type: 'code' },
      confirm_script: SHOWN,
    })
  })

  it('another script is read again, and another name is not', async () => {
    const { onSave } = renderEditor(ofCode())
    const save = () => userEvent.click(screen.getByRole('button', { name: 'Save' }))
    type('Name', 'Green bars')
    await save()
    expect(onSave.mock.calls[0]?.[0]).toEqual({ name: 'Green bars' })

    type('Code', QUIET)
    await save()
    await screen.findByRole('alertdialog')
    expect(onSave).toHaveBeenCalledTimes(1)
    await waitFor(async () => expect(await yes()).toBeEnabled())
    await userEvent.click(await yes())
    expect(onSave.mock.calls[1]?.[0]).toEqual({
      name: 'Green bars',
      code: QUIET,
      confirm_script: { ...SHOWN, code: QUIET },
    })
  })

  it('a stored check keeps what it looks at', () => {
    renderEditor(ofCode({ kind: 'check', task: 'Look', check: { type: 'code' } }))
    expect(screen.queryByRole('tab', { name: 'Watch a page' })).toBeNull()
    expect(box('Code')).toHaveValue(CODE)
  })
})

describe('the page of an automation made of code', () => {
  function renderPanel(shown: Routine) {
    const noop = () => {}
    const onApproveCode = vi.fn()
    renderWithQuery(
      <AutomationPanel
        routine={shown}
        address={null}
        onAddressDone={noop}
        on={shown.enabled}
        switching={false}
        starting={false}
        undoing={false}
        replacing={false}
        refusal={null}
        onRun={noop}
        onToggle={noop}
        onApproveCode={onApproveCode}
        onEdit={noop}
        onUndo={noop}
        onDelete={noop}
        onReplaceAddress={noop}
        onOpenChat={noop}
      />
    )
    return { onApproveCode }
  }
  const its = () => screen.getByRole('region', { name: 'Its code' })

  it('shows the code, its chart, and that no AI runs and no order is placed', () => {
    renderPanel(ofCode({ time_limit: 20 }))

    expect(its()).toHaveTextContent('On INFY on NSE, 5m bars. At most 20 seconds a run.')
    expect(its()).toHaveTextContent('alert("Up")')
    expect(its()).toHaveTextContent('it places no orders')
    expect(screen.queryByText('AI runs')).toBeNull()
    expect(within(its()).queryByRole('button')).toBeNull()
  })

  it('one nobody has read says so, and runs once it was read', async () => {
    const { onApproveCode } = renderPanel(ofCode({ code_approved: false, enabled: false }))

    expect(its()).toHaveTextContent('You have not approved its code as it is now')
    await userEvent.click(screen.getByRole('button', { name: 'Read it and let it run' }))
    const yes = await screen.findByRole('button', { name: 'Let it run' })
    await waitFor(() => expect(yes).toBeEnabled())
    expect(onApproveCode).not.toHaveBeenCalled()
    await userEvent.click(yes)
    expect(onApproveCode).toHaveBeenCalledExactlyOnceWith(SHOWN)
  })

  it('says what its code found last, and how long that took', () => {
    const last_run = routineRun({
      ai: false,
      output: '2 alerts.\nUp',
      duration_ms: 1240,
      conversation_id: null,
    })
    renderPanel(ofCode({ last_run }))

    const found = screen.getByRole('region', { name: 'What its code found last' })
    expect(found).toHaveTextContent('1.2 s')
    expect(within(found).getByText(/2 alerts\./)).toHaveClass('whitespace-pre-wrap')
  })

  it('a run that found nothing new says that', () => {
    renderPanel(ofCode({ last_run: routineRun({ ai: false, output: null, duration_ms: 90 }) }))
    expect(screen.getByRole('region', { name: 'What its code found last' })).toHaveTextContent(
      'Nothing new.'
    )
  })
})
