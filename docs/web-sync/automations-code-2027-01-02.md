# Automations made of code, carried from OpenAlgo web (2027-01-02)

An automation can run code: to report what it found with no AI, or to decide
whether the bot is asked. The web runs Python the trader approved. The desktop
runs OpenScript, the maintainer's decision of 2 January 2027, and starts no
program of the computer. Carried from `59a10bb48`. The web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `a4a9555fd` (#2736), `0a438f652` (#2740) Code, AI, and Check then AI | yes, the code in OpenScript | `src-tauri/src/agent/routines/script/`, `routines/store/scripts.rs` (migration 183) |
| the same, the card that shows a routine's whole code (`RoutineCodeRequest.tsx`) | yes | `src/components/agent/WholeCode.tsx`, `src/lib/agent/automationRequests.ts` |
| `1260b7f75` (#2748) what the last run wrote, on the page | yes | `src/components/agent/automations/AutomationPanel.tsx` |

The code of a web routine is Python, so an import of a web file leaves it out
and says so.

## The same as the web

- Three kinds, chosen when it is made: Code, AI, Check then AI.
- The trader reads the whole code before it runs. What they approve is kept as
  its hash, and a run reads the hash again. Another code does not run.
- 20,000 characters of code, 4,000 characters of what it says, 60 seconds a run
  where none is set.
- Code does not count against the AI runs of a day. Two run at once. A run that
  found nothing is quiet, and a failure is told from the third in a row.
- `routine_code` always asks, at every approval level.

## Different

- **What a script can do.** It reads the last 1,000 closed bars of one chart and
  of at most five others it names. It has no web request, no library, no file,
  no call of OpenAlgo's API (so no positions, funds, order book or option
  chain), no data of a webhook's call, and nothing it keeps from one run to the
  next.
- **No orders.** The web's code may place orders with a key of its own run. A
  script of an automation places none; a strategy's position in it is simulated
  and called so. To trade with a script the trader deploys it from Charts.
- **The chart is part of what is approved**, with its symbol, exchange and
  interval.
- **What a run tells.** A script that can raise an alert speaks when one fired
  on a bar that closed since the run before. Any other tells its plotted values
  for each new bar. The web tells what the program printed.
- **Time limit** 5 to 300 seconds, where the web allows 900: 1,000 bars need few.
- **Intervals** are those OpenScript has a word for: no seconds, quarters or
  years.
- **The card** numbers the lines, folds nothing away, names a line wider than
  what shows and a wide gap with code below it, and shows a replaced script
  below the new one. It takes no yes while a part is missing. The page's own
  dialog also says what the compiler says.
- A character nobody sees is refused by the one list of the app
  (`src-tauri/src/agent/reordering.rs`). The web refuses only those that change
  the reading order.
- There is no Undo for a change of code: an undone script would run without
  having been read again.
- What a script says is text from outside. A bot it woke has its orders on
  cards, whatever the automation's switch says.
