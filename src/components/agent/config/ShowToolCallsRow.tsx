/**
 * The tool calls switch. Off, the default, a chat shows what is being done
 * in plain words and then its answer; on, it also shows every tool step and
 * the model's reasoning, for looking into what was done.
 */

import { SettingSwitchRow } from './SettingSwitchRow'

export const SHOW_TOOL_CALLS_TITLE = 'Show tool calls'

export function ShowToolCallsRow() {
  return (
    <SettingSwitchRow
      setting="show_tool_calls"
      title={SHOW_TOOL_CALLS_TITLE}
      noun="tool calls setting"
    >
      Shows each step taken for an answer, the tool it called and what came back, and the model's
      reasoning, above the answer. Off, a chat shows what is being done in plain words while it
      works, then the answer. Approvals, questions for you, charts, errors and refused orders show
      either way.
    </SettingSwitchRow>
  )
}
