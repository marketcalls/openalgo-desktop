# Automations that trade on their own, carried from OpenAlgo web (2027-01-02)

The one way an order of the Agent's is placed with nobody asked. Carried from
`59a10bb48`. The web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `0f7e35cc4` (#2692) a scheduled routine trades on its own | yes, with the differences below | `src-tauri/src/agent/routines/alone.rs`, `agent/run/unasked.rs`, `agent/tools/orders/unasked.rs` (migration 181) |
| `a4a9555fd` (#2736) the orders a run placed, on its row | yes | `routines/store/orders.rs`, `routines/reports/reading.rs` |

## The same as the web

- Off as shipped. The trader turns it on for one automation, on the Automations
  page.
- Only a run of the automation's own schedule, at most 5 minutes late. At most
  10 order calls, each with all its arguments, order tools only. The run has no
  skills.
- Each approval reads the switches again. An order whose quote, or whose funds
  for a buy, cannot be read is refused.
- An order without an answer ends the run and is never sent again.

## Stricter than the web

- Once a run has read text from outside (a web page, a search result, a
  connector, a file, an event), its orders wait for the trader.
- A bot that holds something from an imported file cannot have the switch. The
  page says why.
- 15 minutes after its time a run asks, by the clock on the wall, and so it does
  where that clock was set back to before its time. An order is sent within 2
  minutes of its approval or refused. A computer that sleeps in the middle of a
  run does not place the morning's order in the afternoon.
- The order is on the run's row before it is sent, or it is not sent.
- Everything is read a second time right before the order is sent, the sign-in
  and the broker account included.
- A message the trader writes into the run, or the answer to a card, ends it.
- The trader's yes holds for the automation as the page showed it. One that a
  bot changed meanwhile is not switched on.
- A setup card, an import into the bot, and the deletion of the bot's model turn
  the switch off, as a change of the task from a chat does.
- A dialog asks before the switch goes on. It shows the whole task, the most order calls in a day, and which
  order limits are set.
- A name, a task or search words with a character nobody sees, or one that turns
  the text around it, does not get the switch. The server judges, by the one
  list the desktop has for scripts and flows (`src-tauri/src/agent/reordering.rs`),
  and the dialog shows what it found.

## Different

- The strategy on its orders is "OpenAlgo Automation N", N the automation's
  number, where the web has the Agent's own. The order alerts go by it: a
  program of the trader's that sends this name itself is told of in the same
  words. The audit trail and the run's row are not.
- The last run of a one-time automation, or of one with a number of runs, trades
  as the others do. On the web the clock has switched it off by then, which
  counts as a pause.

## For the web

The web looks for such characters in an automation's code only, and only for
those that change the reading order (`routine_code.py`). Its cards to resume or
delete a routine and the editor with the switch "May trade on its own" show the
name and the task as they are stored, so a task a bot wrote can hold a part that
the trader does not see and says yes to.

## Not there, as on the web

- No limit adds up the orders or the loss of a day over all runs of an
  automation. The dialog says so.
