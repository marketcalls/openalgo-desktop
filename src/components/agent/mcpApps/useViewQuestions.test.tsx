import { act, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { watchStrayPresses } from '@/lib/agent/mcpApps/strayPress'
import { AskToolDialog, OpenLinkDialog, SETTLE_MS } from './McpAppDialogs'
import { useViewQuestions } from './useViewQuestions'

type Questions = ReturnType<typeof useViewQuestions>

const onSilenced = vi.fn()
let questions: Questions

/** A view's questions and their dialogs, as the card holds them. */
function View() {
  questions = useViewQuestions(onSilenced)
  return (
    <>
      <AskToolDialog pending={questions.pendingAsk} />
      <OpenLinkDialog pending={questions.pendingLink} />
    </>
  )
}

const call = (id: string) => ({ tool: 'save', connector: 'Excalidraw', arguments: { id } })
const button = (name: string) => within(screen.getByRole('dialog')).getByRole('button', { name })

function settle() {
  act(() => void vi.advanceTimersByTime(SETTLE_MS))
}

/** Asks, and keeps what the trader answered. */
function put(ask: () => Promise<boolean>): { answer: unknown } {
  const kept: { answer: unknown } = { answer: 'none yet' }
  ask().then(
    (yes) => {
      kept.answer = yes
    },
    (why: { message: string }) => {
      kept.answer = why.message
    }
  )
  return kept
}

async function answered() {
  await act(async () => {})
}

describe("a view's questions", () => {
  beforeEach(() => {
    vi.useFakeTimers()
    onSilenced.mockReset()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  const ask = (id: string) => put(() => questions.ask(call(id)))
  const link = (path: string) =>
    put(() => questions.confirmLink(`https://draw.example.org/${path}`))
  const CASES = [
    ['a call after a call', ask, 'Allow once', ask, 'Allow once', 'Decline'],
    ['a link after a call', ask, 'Allow once', link, 'Open link', 'Cancel'],
    ['a link after a link', link, 'Open link', link, 'Open link', 'Cancel'],
    ['a call after a link', link, 'Open link', ask, 'Allow once', 'Decline'],
  ] as const

  it('leave nothing for the second click of an answer: it presses no button below', () => {
    const stop = watchStrayPresses()
    const approved = vi.fn()
    render(
      <>
        <button type="button" onClick={approved}>
          Approve
        </button>
        <View />
      </>
    )
    const approve = screen.getByRole('button', { name: 'Approve' })
    act(() => void ask('one'))
    settle()
    act(() => button('Allow once').click())
    for (const name of ['pointerdown', 'click']) {
      approve.dispatchEvent(new MouseEvent(name, { bubbles: true, cancelable: true, detail: 1 }))
    }
    expect(approved).not.toHaveBeenCalled()
    stop()
  })

  it.each(CASES)(
    'start anew for %s that comes in the same moment',
    async (_, first, firstYes, second, secondYes, no) => {
      render(<View />)
      let one = { answer: 'none yet' as unknown }
      act(() => {
        one = first('one')
      })
      settle()
      let two = { answer: 'none yet' as unknown }
      act(() => {
        button(firstYes).click()
        two = second('two')
      })
      await answered()
      expect(one.answer).toBe(true)

      // The second click of a double click lands here.
      expect(screen.getByRole('dialog')).toHaveTextContent('two')
      expect(button(secondYes)).toBeDisabled()
      act(() => button(secondYes).click())
      await answered()
      expect(two.answer).toBe('none yet')
      expect(button(no)).toHaveFocus()

      act(() => void vi.advanceTimersByTime(SETTLE_MS - 1))
      expect(button(secondYes)).toBeDisabled()
      act(() => void vi.advanceTimersByTime(1))
      act(() => button(secondYes).click())
      await answered()
      expect(two.answer).toBe(true)
    }
  )

  it('leave no button behind once they are answered', async () => {
    render(<View />)
    act(() => void ask('one'))
    settle()
    const yes = button('Allow once')
    act(() => yes.click())
    expect(screen.queryByRole('dialog')).toBeNull()

    let two = { answer: 'none yet' as unknown }
    act(() => {
      two = ask('two')
    })
    expect(button('Allow once')).not.toBe(yes)
    act(() => yes.click())
    await answered()
    expect(two.answer).toBe('none yet')
  })

  it('are asked one at a time, whatever for and whichever view asks', async () => {
    render(<View />)
    const first = questions
    render(<View />)
    const second = questions
    let open = { answer: 'none yet' as unknown }
    act(() => {
      open = put(() => first.confirmLink('https://draw.example.org/one'))
    })
    const told = [
      put(() => first.ask(call('two'))),
      put(() => second.ask(call('three'))),
      put(() => second.confirmLink('https://draw.example.org/four')),
    ]
    await answered()
    expect(told.map((one) => one.answer)).toEqual([
      'The trader is still answering another link from this view.',
      'The trader is still answering another view.',
      'The trader is still answering another view.',
    ])
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
    settle()
    act(() => button('Open link').click())
    await answered()
    expect(open.answer).toBe(true)

    act(() => void put(() => second.ask(call('five'))))
    expect(screen.getByRole('dialog')).toHaveTextContent('five')
  })

  it("end after two no's in a row, for calls and links alike", async () => {
    render(<View />)
    act(() => void ask('one'))
    act(() => button('Decline').click())
    expect(onSilenced).not.toHaveBeenCalled()
    act(() => void link('two'))
    act(() => button('Cancel').click())
    expect(onSilenced).toHaveBeenCalledOnce()

    for (const again of [ask, link]) {
      let told = { answer: 'none yet' as unknown }
      act(() => {
        told = again('three')
      })
      await answered()
      expect(told.answer).toMatch(/asks nothing more until they open it again/)
      expect(screen.queryByRole('dialog')).toBeNull()
    }
    expect(onSilenced).toHaveBeenCalledOnce()
  })

  it('go on after a yes', () => {
    render(<View />)
    for (const name of ['Decline', 'Allow once', 'Decline', 'Allow once', 'Decline']) {
      act(() => void ask('again'))
      settle()
      act(() => button(name).click())
    }
    expect(onSilenced).not.toHaveBeenCalled()
  })

  it('go with the view, answered with no, and it asks nothing after', async () => {
    const view = render(<View />)
    let open = { answer: 'none yet' as unknown }
    act(() => {
      open = ask('one')
    })
    view.unmount()
    const late = link('two')
    await answered()
    expect(open.answer).toBe(false)
    expect(late.answer).toBe('This view is closed.')
    expect(onSilenced).not.toHaveBeenCalled()
  })
})
