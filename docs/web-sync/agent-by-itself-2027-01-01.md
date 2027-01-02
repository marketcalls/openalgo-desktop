# What the Agent starts by itself, and the Inbox, carried from OpenAlgo web (2027-01-01)

The web's answers with nobody watching, its run queue, its Inbox, check-backs
and watches on prices and orders, at `59a10bb48`. The web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `f34caceee` (#2670) a bot comes back to a chat at a time it set | yes | `src-tauri/src/agent/check_backs/` (migration 152), `tools/check_back.rs` |
| `bfc8664c0` (#2674) a bot watches a price | yes | `agent/watches/` (migration 153), `tools/watch.rs` |
| `b57cc9a73` (#2675) a bot watches an order; the order part of `742144e25` (#2908) | yes | `agent/watches/orders.rs`, `order_state.rs` |
| `90936f2f1` (#2676) an Inbox, `1260b7f75` (#2748) it shows what needs you, `1497c1fb0` (#2846) a card only once its item is kept | yes, without the parts of routines and engines | `agent/inbox/` (migration 151), `src/components/agent/Inbox.tsx` |
| `0031d629c` (#2677) reports reach the alert channels | the sending, for check-backs and watches | `agent/also_send/`, `agent/leaving.rs` |
| `d52991419` (#2749) background runs wait in a queue | its lane for answers; the desktop has no code runs and no engines | `agent/unattended/` (migration 150) |
| `81c21be19` (#2781) a WhatsApp logout is told once | its Inbox item; the alert was here | `messaging/channels/notice.rs` |
| `8aaaea4d0` (#2698) connector pages | the Inbox item of a sign-in a bot needed | `agent/inbox/mod.rs` |
| `14308052a` (#2618) a repeated call and a silent turn | nothing new: the notice was here (`agent/run/repeats.rs`), and a provider that sends nothing for five minutes ends the answer (`agent/run/client.rs`), as does a quarter of an hour in all | |

Left out, with no row in their place: routines and the page Automations with
its switches and Pause all (#2671, #2756), which a later part brings; runs of
code and commands, engines, export and import. The desktop's routes that page
needs are there
([frontend-backend-contract.md](../port/frontend-backend-contract.md)).

## Answers OpenAlgo starts

- **Every order waits for the trader**, as in every answer, whoever started it.
  Nothing in this part approves anything.
- **What lasts waits too.** A note, a learned skill and a save ask on a card in
  an answer OpenAlgo started, at Full access as well. The web saves them: it
  tells the two cases apart only by what the chat has read.
- **An id of the app's own.** Such an answer runs in no browser's session but in
  one that lasts while a browser is signed in and the keys are unlocked
  (`session::of_the_app`). It ends with the last sign-out, lock, password change,
  fresh start, reset and day, and the answer is stopped then. The web starts
  them as long as the process runs.
- **An approval holds under what it was asked under** (`unattended/ties.rs`):
  live or analyzer mode and the broker account, for every approval, and the
  app's own session for an answer OpenAlgo started. It is looked at after the
  one claim, so a switch is either seen or comes after the yes. On the web a
  card asked in live mode can be approved in analyzer mode, and the other way
  round.
- The trader's own card stays its ten minutes for whoever signs in next, as
  before.
- A work item that waited ten minutes because its chat was answering, or waited
  for the trader, is skipped and says so. The web tries a check-back for 12
  hours then.
- No answer OpenAlgo started is read by noticing.

## The Inbox

- "Needs you" goes to no channel until the trader ticks it
  (`categories::on_by_default`), because it says what an order nobody has
  approved would do. On the web every channel nobody has changed carries it.
- The title of a start that failed is "Bot Could Not Start", for check-backs and
  watches have no task that failed.
- A second answer to an approval is told how the first one ended, also in the
  chat. The web says only that it was answered.
- Approve is refused on the server too while something of the order is missing.
- An item for an order that cannot be kept stops the card, as on the web: both
  are written in one transaction.

## Check-backs

- **Where an answer also goes is the trader's choice.** A channel the bot names
  counts in the trader's own turn of a chat that has read nothing from outside.
  Anywhere else the bot can only keep what the trader chose before, or send to
  less, and it says so. On the web a page can ask the bot to send its answers out.
- **A text that leaves is searched for the broker's account number**, besides
  the keys and what a text names a password, a token or a code itself. Of the
  last the web masks one word; here the line goes from there on, or the next one
  where it ends with the name, and the message says that the rest is in the chat.
- **A text is searched for secrets as it is read, too** (`agent/leaving.rs`).
  `AB**1234**`, `AB\_1234` and an id with a zero-width space inside are no id as
  they are written and one on the phone. Where that look finds one, the plain
  words go out, masked. It happens before the text is cut and before Telegram's
  own escaping, and in the alerts of the Inbox as well.
- **A note keeps the chat marked.** A note made after the chat read text from
  outside says what that text wanted, and it stays when the trader edits the
  message above it and the text goes. The mark is set in the transaction that
  stores the note, also for a watch.
- An answer that waited for an approval is sent on once it has gone on and
  ended. The web sends only an answer that ended at once.
- Each channel has one queue of twenty. What still waits at the sign-out is not
  sent.
- **A report's question reaches each channel once.** A channel the report goes to
  has the question in it, and where the report was not taken the "Needs you" alert
  goes to that channel alone. On the web the alert then goes to every channel the
  report was not meant for, which have had the one of the Inbox's item already.
- A list that cannot be read says so above the message box. The web shows none.

## Watches

- **Every price counts.** The feed's prices are judged in memory as they come,
  in their order, and the one that meets the level is the one the bot is told.
  The web looks at the last price every 15 seconds and misses what happened
  between. An instrument the feed is silent on is asked for every 15 seconds.
- **Nothing there waits for the database.** What was met stays in a list until it
  is stored; a store that fails is tried again every two seconds.
- While nobody is signed in nothing is watched, for prices and for orders.
- **A watched order belongs to its account.** The row keeps a hash of the
  connected account, or that the order is the sandbox's, and only that book ends
  it. The web goes by the trader and the order number.
- An update that says an order "still works" although a cancel was refused, and
  the completion of one fill, end no watch. The second has the order book read.
- The book is read when an update may have been missed: after a sign-in, a new
  broker session, a stream that was down, a lost update, a sleep, and when a
  paused watch goes on. While analyzer mode is on the broker's book is not read.
- A broker's own words for a rejection count as text from outside: the chat is
  marked when the watch fires.
- A watch whose time is over never fires, also after a long sleep.
- A price is written with the digits of its tick (1,234.0525 for a currency
  pair), for the bot and on the page. The web rounds to two.
- Ten minutes of an open market without a broker are one item in the Inbox. The
  web says nothing.

## For the web

Each of these is in the web at `59a10bb48` and worth a fix there:

1. A check-back's answer goes to Telegram because a page the bot read asked for
   it (`send_to` in `services/agent/tools/check_back.py` and `tools/watch.py`).
2. The broker's account number leaves as it is, and a key leaves when marks of
   bold or an unseen character stand inside it (`services/agent/outbound.py`).
3. A price that touched the level between two looks is missed
   (`services/agent/watches.py`).
4. An order of the same number in another account, or in the sandbox, ends a
   watch (`services/agent/order_watches.py` `settle`: it reads the trader and
   the number, not `paper` and not the account).
5. A card asked in analyzer mode places a live order when it is approved after
   the switch to live: the mode is read when the order runs
   (`services/agent/tools/orders.py` `_analyzer_mode`), and nothing compares it
   with the one the card was asked under.
