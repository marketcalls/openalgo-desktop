import { afterEach, describe, expect, it } from 'vitest'
import { arrowMayTrade } from './orderKeys'

const press = (target: EventTarget | null, more: Partial<KeyboardEvent> = {}) => ({
  target,
  defaultPrevented: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  ...more,
})

function on(html: string, selector: string, more?: Partial<KeyboardEvent>) {
  document.body.innerHTML = html
  return arrowMayTrade(press(document.querySelector(selector), more))
}

afterEach(() => {
  document.body.innerHTML = ''
})

describe('arrowMayTrade', () => {
  it('takes an arrow pressed on the page or on a button', () => {
    expect(arrowMayTrade(press(document.body))).toBe(true)
    expect(arrowMayTrade(press(document))).toBe(true)
    expect(on('<button>Buy Call</button>', 'button')).toBe(true)
  })

  it('leaves an arrow something else has already used', () => {
    expect(arrowMayTrade(press(document.body, { defaultPrevented: true }))).toBe(false)
  })

  it.each(['combobox', 'option', 'tab', 'radio', 'slider', 'separator', 'menuitem'])(
    'leaves an arrow pressed on a %s, or inside one',
    (role) => {
      expect(on(`<div role="${role}"><span>x</span></div>`, `[role="${role}"]`)).toBe(false)
      expect(on(`<div role="${role}"><span>x</span></div>`, 'span')).toBe(false)
    }
  )

  // useScrollStop makes a table wider than its panel a Tab stop, and the
  // arrows scroll it then. A button in its rows is not the box itself.
  it('leaves an arrow that scrolls a focused table', () => {
    const table = '<div data-slot="table-container" tabindex="0"><button>Close</button></div>'
    expect(on(table, '[data-slot]')).toBe(false)
    expect(on(table, 'button')).toBe(true)
  })

  it('leaves every arrow while a dialog is open, wherever the focus is', () => {
    const dialog = '<div role="dialog" data-state="open"></div><button>x</button>'
    expect(on(dialog, 'button')).toBe(false)
    expect(on(dialog.replace('"open"', '"closed"'), 'button')).toBe(true)
  })
})
