/**
 * The quick model switch. A short message with nothing to act on goes to a
 * faster model of the same provider, when the operator has one; anything that
 * could place an order stays on the model they chose, and a routed answer is
 * offered no order tools. Desktop: the row also says that, and that the same
 * model writes the summary of a long chat.
 */

import { SettingSwitchRow } from './SettingSwitchRow'

export const QUICK_MODEL_TITLE = 'Quick model for simple questions'

export function QuickModelRow() {
  return (
    <SettingSwitchRow setting="quick_model" title={QUICK_MODEL_TITLE} noun="quick model setting">
      A short question with nothing to act on goes to a smaller, faster model from the same
      provider, such as Haiku or a mini model, when you have added one. It also writes the summary
      of a long chat. Anything that could place an order stays on the model you chose, and the quick
      model can never place one.
    </SettingSwitchRow>
  )
}
