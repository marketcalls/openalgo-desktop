/**
 * The noticing switch. After every few messages the trader types in a chat, a
 * model points at the sentences in which they say something lasting about
 * themselves, and that bot's memory keeps those sentences as they wrote them.
 * Off by default: it is a model call they did not ask for.
 */

import { SettingSwitchRow } from './SettingSwitchRow'

export const MEMORY_NOTICE_TITLE = 'Notice lasting facts in chats'

export function MemoryNoticeRow() {
  return (
    <SettingSwitchRow setting="memory_notice" title={MEMORY_NOTICE_TITLE} noun="noticing setting">
      After every six messages you type in a chat, a model looks for sentences in which you say
      something lasting about yourself, such as how you trade, and that bot's memory keeps them word
      for word, marked noticed. A message that looks pasted is left out. Nothing is kept from a chat
      that has read a web page, a file, an uploaded skill or a connector's answer, nor while the bot
      uses a skill you uploaded or holds something from a file you imported. Each read is a model
      call billed like an answer, by the chat's model or, while the quick model is on, by that one.
    </SettingSwitchRow>
  )
}
