import { screen, userEvent } from '@/test/test-utils'

/** In an open model menu, the row of `model` of the AI in use. */
export async function modelOfThisAi(model: string | RegExp) {
  await userEvent.click(await screen.findByRole('menuitem', { name: /^Model: / }))
  return screen.findByRole('menuitemradio', { name: model })
}

/** In an open model menu, opens the AI page and browses `ai`, whose models it then lists. */
export async function browseAi(ai: string | RegExp) {
  await userEvent.click(await screen.findByRole('menuitem', { name: /^AI: / }))
  await userEvent.click(await screen.findByRole('menuitem', { name: ai }))
}

/** In an open model menu, the row of `model` on `ai`'s page. */
export async function modelInMenu(ai: string | RegExp, model: string | RegExp) {
  await browseAi(ai)
  return screen.findByRole('menuitemradio', { name: model })
}
