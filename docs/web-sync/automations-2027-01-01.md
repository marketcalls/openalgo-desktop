# Automations of the Agent's bots, carried from OpenAlgo web (2027-01-01)

A bot does a task by itself: at set times, when something happens to an order,
when a service calls its address, or when a page changed. The web calls it a
routine in its tables and its code, and so does the desktop; the trader reads
"automation". Carried from `59a10bb48`. The web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `d78427d47` (#2671) a bot does a task on a schedule in a chat of its own | yes | `src-tauri/src/agent/routines/` (migration 160) |
| `af9c5a9ad` (#2726) schedules to the minute, in words or cron, a daily limit on AI runs | yes | `routines/schedule/`, `routines/limits.rs` |
| `751bca29e` (#2732) the page Automations, its calendar and its Undo | yes | `src/components/agent/automations/`, `routines/ahead.rs`, `routines/changes.rs` |
| `1260b7f75` (#2748) results report into the bot's chat | yes | `routines/reports/` (migration 161) |
| `0031d629c` (#2677) reports reach the alert channels | yes, through the sending of check-backs and watches | `routines/reports/places.rs`, `agent/also_send/` |
| `1cb86752a` (#2681) started by a webhook call or an event | yes | `routines/calls/`, `routines/happenings/`, `routines/webhooks/` (migrations 162 and 163) |
| `a4a9555fd` (#2736), `0a438f652` (#2740) Code, AI, and Check then AI | the page watch of Check then AI here, code in [automations-code-2027-01-02.md](automations-code-2027-01-02.md) | `routines/pages/` (migration 164), `agent/tools/websearch/watched.rs` |
| `d73365655` (#2756) Pause all and a switch for each bot | the automations' switch | `routines/switches.rs` |
| `d52991419` (#2749) background runs wait in a bounded queue | its lane for answers was here | `agent/unattended/` |
| `303d84780` (#2750), `a3dc5eef3` (#2792), `6601794f6` (#2795) the trading panel, findings, one row of icons | what concerns automations | the same places |
| `0f7e35cc4` (#2692) a scheduled routine trades on its own | later | [automations-trading-2027-01-02.md](automations-trading-2027-01-02.md) |

Code runs, the code check and the cards to read such code came later, in OpenScript:
[automations-code-2027-01-02.md](automations-code-2027-01-02.md).

## An automation approves nothing

- Every order of a run waits for the trader, whatever started it, at every
  approval level, but for the one case in
  [automations-trading-2027-01-02.md](automations-trading-2027-01-02.md). Without "May offer orders" a run has no order tools.
- A bot makes, changes, pauses, resumes and deletes automations when the trader
  asks. Whatever leads to more than the bot could have made by itself in that
  chat waits on a card: more runs, a page where the chat may not go on the web,
  any change of one that may offer orders or whose reports also go to a
  channel, a delete, and every change in a chat that has read text from outside.
  The card says where the reports go. The web asks for a delete, for code and
  for the resume of one that trades.
- A pause or a resume carries no other change. A run has none of these tools.
- Keys in names and tasks are masked, and unseen characters are refused.

## Times and runs

- Nothing runs while nobody is signed in, for the keys are locked then. The web
  runs as long as its process does. A time that passed is told as "OpenAlgo was
  closed, or you were signed out".
- A run that waited ten minutes on the line is skipped and says so. The web
  tries for 12 hours.
- A run whose answer died with the app is closed at the next look, with a
  sentence.
- Runs past the newest 200 go with their chats, except a chat the trader wrote
  in.
- A change of the page that leaves an option out keeps it.

## Reports

- A run the trader stopped reports nothing. One that broke off says so after
  what it had written.
- A chat is marked as having read text from outside when the run had, in the
  transaction that writes the report, also where the run's chat is gone.
- What an answer to a report's question may do follows the run and the
  automation as it is now.
- The tables of what a run drew follow what it said, before its question, as on
  the web (marketcalls/openalgo#2884). A report holds 8,000 characters: a table
  that does not fit is left out whole and a line says so, where the web cuts the
  report in the middle of a row.
- The cards of a dashboard are told as on the web (#2888, `dashboard_text.py`
  and `shown_numbers.py`; the cases are recorded by
  `scripts/agent/capture_web_dashboards.py`), except for this:
  - A figure that is missing stays missing. The web writes a missing step of a
    bridge as "+0", starts a bridge without a first figure at 0, and gives 0 as
    the sum of a column without a figure; the desktop writes "-" for each.
  - A dashboard holds 5,000 characters of a report. A table that does not fit is
    left out whole and its card is named with the others that only the view
    shows. The web has no such limit and cuts the report instead.
  - Every cell, figure and name is paid for from the budget the program is read
    with before it is made, and so is a field a plain chart names again. The web
    pays for what it reads and not for what it makes of it: a program of 1,000
    characters can ask it for hundreds of grids of thousands of cells.
  - A name in the line of what only the view shows has 100 characters at most.
  - Maps are not told, as no view of the desktop draws one.

## Events

- **An order of the Agent, a bot or an automation starts nothing.** The desktop
  writes down who placed an order when it is placed and goes by that, also after
  a restart and for a late update. An order it wrote nothing down of, one placed
  in the broker's own app for one, starts nothing, and so does an order placed
  while an order call of the Agent or a tool of a connector was under way. The
  web goes by the strategy name and the Agent's own records. An order that the
  trader's own AI client places over MCP is the trader's, here as there.
- What happened before an automation was made or turned on does not start it.

## The webhook address

- A paused automation, a bot that is off, Pause all, a signed-out trader and a
  replaced address all get the answer of an unknown one. The web says "paused".
  A closed address counts as a wrong one and never toward a ban of its caller.
- Replacing an address also ends the runs it started that still wait.
- Secrets are taken out of plain text and forms as well, by their name and by
  their shape.
- The address is taken with `POST` only, through the tunnel too, and is masked
  in the traffic log whatever its case.

## The page watch

- A page is read through the trader's own Exa, Firecrawl or TinyFish key, and
  from this computer where there is none, as every page the Agent reads here,
  one web call for each look, within the day's web calls. The web always reads
  the page itself and counts no call. With no key and reading from this computer
  switched off, making one is refused with a sentence.
- Each look asks for the page as it is now, not for the service's kept copy.
  Another service than last time reads the same page differently, so the first
  read after such a change is only kept.
- A key in the address is shown to the trader alone, on the page and on the
  card. The bot and its provider get the address without a login, and of its
  query only what is plainly no key: short values of letters alone, or a number,
  a date or a time. What was masked is taken out of the page's text as well,
  from four characters on. The web sends it whole.
- A page that could not be read is told of in a sentence of OpenAlgo's own for
  each kind of failure. What the provider wrote is neither told nor logged.
- A change stays new until the bot's answer about it has started.
- The switches, the limit, the page and the sign-in are read again after the
  page was read, for that takes seconds.

## In a file

Automations and price watches are part of the file the Agent is moved with. What
comes in is off: see [move-2027-01-01.md](move-2027-01-01.md).

## Quitting and updating

The question at quit names every automation that is on, and an update's restart
those that run or are due within ten minutes. The web is a server and has
neither.

## For the web

Each of these is in the web at `59a10bb48` and worth a look there:

1. A watched page that changed is taken as read although its bot never heard of
   it: `services/agent/routine_jobs.py` `start_woken` stores the new text unless
   the start was busy, so also when it was refused (no model, a limit reached).
   The next look finds no change.
2. A secret in a plain-text call reaches the model. `_scrubbed_text` in
   `services/agent/routine_triggers.py` takes out the addresses of automations
   only, and in JSON and forms a key goes only by the name it stands under.
3. A replaced webhook address still has the runs it started: `set_routine_webhook`
   in `database/agent_db.py` changes the digest and leaves a run that waits.
4. The tabs of the page Automations name a panel that is not there
   (`aria-controls`; `AutomationsPage.tsx` "Show as", `AutomationEditor.tsx`
   "Started by"). `aria-controls={undefined}` on each tab ends the finding.
