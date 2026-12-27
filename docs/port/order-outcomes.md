# Order placement outcomes: per-broker status

Codex LOG-08. A placement has three outcomes: accepted (an order id),
refused (provably never sent, or the broker said no) and uncertain (sent,
or maybe sent, with no definite answer). The rules live in
`src-tauri/src/brokers/common/outcome.rs`; this page tracks what each
adapter marks.

## The rule: inside a placement the default is uncertain

Every adapter `place_order` runs inside `outcome::placing`. In there:

- **An error is a refusal only when the adapter marks it as one**
  (`AppError::Refused`, built by `outcome::refusal`, `refusal_with_status`
  or `definite`): a readable answer from the broker that says the order was
  not placed, or a refusal before anything was sent. Errors that cannot
  follow a send (validation, a missing session, a symbol not found, a
  refused session) are refusals too.
- **Everything else is uncertain**: an unmarked `AppError::Broker`, an
  unreadable answer, a socket or I/O failure, a transport error after the
  request may have been sent (`outcome::after_send`), a success without an
  order id. An adapter nobody reviewed therefore errs on the safe side: its
  refusals read as uncertain, never its uncertainties as refusals.
- **A server error taints the placement.** `http::read_json` (and adapters
  with their own transport, through `outcome::note_server_error`) record a
  5xx; a `refusal` after it in the same placement stays uncertain, so an
  error body on a 5xx never reads as "not placed". A session error
  (`AppError::Auth`) after a 5xx in the same placement is uncertain too
  (review P2-4: XTS, Noren, Firstock, HDFC Sky, Motilal, HDFC Securities
  and Upstox read a session error from the body whatever the status);
  `outcome::placing` settles it before returning, and the wire keeps the
  session error's 403.
- **A success status (2xx) is a refusal only with the broker's explicit
  failure marker.** `outcome::not_accepted` decides an answer without an
  order id: 5xx uncertain, 4xx refused, 2xx refused only when the adapter
  read a failure status or error field; `{}`, `null` or a body without the
  success marker are uncertain.
- **Steps before the send do not count against the order.**
  `outcome::before_send` wraps a quote read for market protection, a
  client-id lookup and similar: its failure is a refusal (nothing was sent)
  and a 5xx it met does not taint the order's own answer. Firstock's and
  5paisa's MARKET price quotes run there too (review P2-3).
- **A rate limit (429) on an order is a refusal**: the broker turned it
  away before processing (Groww, INDmoney and the shared `read_json`).
- Outside a placement (books, quotes, modify, cancel) a refusal is an
  ordinary `AppError::Broker`, as before.

The `/api/v1` wire does not change: `Refused` answers 400 with the broker's
text like `Broker` did, and an uncertain answer keeps its old status and
body (the broker's text with 400, an internal failure with 500). The
outcome travels beside the reply for in-process callers (strategies,
scalping, OpenScript, MCP).

An uncertain placement is never placed again (and is announced as
`order.unconfirmed`, never `order.failed`); the reconciler is woken at once.
It looks the order up in the broker's order book (`find_placed`, P1-4):

- by client tag only, when the broker reports every order's tag
  (`Broker::reports_order_tags`, today Zerodha, Angel, Kotak and the XTS
  family: a capability, never guessed from the rows) and the placement carried one.
  For the XTS family the adapter says which row has the tag, also where the
  member leaves it out ([XTS](#xts-a-member-that-may-not-return-the-tag));
- otherwise by symbol, exchange, side, quantity, product and shape (price
  type, where a MARKET order may show as LIMIT and an SL-M as SL after
  market price protection; limit and trigger prices) among orders nobody
  owns and that carry no other order's tag, whose own timestamp is readable
  and no more than 60 seconds before the placement. A row whose time cannot
  be read is never taken. Several candidates are never guessed between.

Whoever keeps an uncertain order keeps its tag with it: a strategy, the
scalping page and its stops, and an OpenScript run. That holds too for each
order of a scalping Close, which is recorded with the position's exit orders
([below](#one-sender-per-scalping-position)), and for a run's order approved in
the Action Center: its record keeps the tag
(`pending_orders.client_tag`, migration `109_pending_orders_client_tag`) and
the run takes it from there at the next pass (`store::adopt_client_tags`).
Everyone else (baskets, options orders, close position, close-all, Flow, the
bots, the agent, MCP and API clients) reports the uncertain answer and keeps
no order to look for.

**Known limit: the app stopped between sending an order and keeping its
tag.** The adapter makes the tag while it sends, so an order that was on its
way when the app stopped or crashed has none. At a broker whose book shows
tags (Zerodha, Angel, Kotak, an XTS member that returns them) its row carries a
tag nobody knows, and an order a program sent through the API looks the same.
It is not taken by its details: it stays unconfirmed, and "Not placed" is
refused while the book shows it. At a broker without tags it is found by its
details as before; at an XTS member without tags it is not, as the adapter
only knows the orders of this run of the app.

Multi-order replies (close-all, basket, split, and an options order's split
and legs) carry "some order has no definite answer" beside the web's wire
shape (P1-5). Every close-all override runs each exit inside
`outcome::placing` and records it with `CloseAllResult::record`. A split, an
options split included, stops at the first chunk whose answer was lost and
reports the rest as not sent (the web keeps sending). The legs of a
multi-leg options order are independent orders, like a basket's: a lost leg
holds back nothing, and the reply names it (PROD-TR-02). This is the web's
behaviour and the maintainer's decision (2026-10-23): the desktop keeps
sending the remaining legs after a refused or uncertain one, even when that
leaves a short leg without its hedge, and says so in the reply instead of
holding them back. An Action Center
approval whose answer was lost, in full or for one leg or chunk, stays
`submitting` (unconfirmed): never marked rejected or partial, never sent
again, across a restart too.

A live GTT placement follows the same rule (1.0.10,
`gtt_service::live_place_reply`): an `AppError::Uncertain` from any GTT
adapter travels beside the reply as uncertain, so an Action Center approval
of `placegttorder` stays `submitting` and MCP reports the outcome unknown.
The wire keeps each broker's web answer: Pocketful's adapter writes its web
plugin's 502 "check the GTT list" sentences, and another broker's unknown
answer (Zerodha's or Upstox's 2xx with neither marker) keeps the 500
`Failed to place GTT due to internal error` (`UNKNOWN_GTT_ANSWERED_502`).

A strategy exit whose order row cannot be written is not sent (P2-6): it
could not be found again if its answer were lost.

## XTS: a member that may not return the tag

Every XTS order goes out with its own tag, and Symphony's documents say the
order book echoes it. 5paisa XTS is taken to
(`XtsHooks::returns_order_tags`); for the other six members the book just read
tells. One function judges every row (`families/xts/lost_orders.rs`,
`SentOrders::judge`), and the look-up right after the order, the reconciler
and the check behind "Not placed" all read its verdict (`Standing`):

1. **A row with the order's own tag is the order**, whatever else it says.
2. **A book that shows a tag OpenAlgo sends returns tags**: one of its own (the
   whole form, `oa` and 16 hex digits) or the text `openalgo`, which OpenAlgo
   web and this app up to 1.0.14 send with every order. Then an order is
   found by its tag alone. A row without a tag, or with one OpenAlgo does not
   make, is never taken for it, but may be it: the member may have dropped or
   changed the tag, and the text `openalgo` may be an order 1.0.14 lost.
3. **Otherwise the order is found by its details**: segment, instrument, side,
   product, quantity, price type and prices, when it is the only row the
   order could be and the order the only unanswered one the row could be. The
   row must also carry no tag, name an API as its source (`GeneratedBy`),
   have been placed (`OrderGeneratedDateTime`) within a minute of the order,
   and have come after the first minute of this run of the app; and the order
   must have been sent at least a second ago.

A row with another of OpenAlgo's own tags is that other order. A row that is
certainly not the order is `Another`: an order the app already has the number
of, one placed by hand, one that ended without a fill. A row that may be it is
`Unclear`: it is never taken, and "Not placed" is refused while its details
fit. An order the reconciler found by its details is no longer looked for, and
its row stays its own (`Broker::lost_order_found`), so an equal order lost
within the same minute can be found too. What each condition is for:

| Case | Without it | Verdict |
| --- | --- | --- |
| The trader places the same order by hand in the member's terminal, website or app | The exit is tied to the trader's own order | Not it, by `GeneratedBy` (Symphony's `OrderSource`). A row that does not say its source: unconfirmed |
| Equal orders in a basket, a split order's equal children | The second one gets the first one's number, and half a position reads as closed | Not it once the first has its number; while neither has, unconfirmed |
| A retry after a refused try that left a rejected row | The exit reads as failed and is sent again while the lost one may be working | Never found by a rejected row, or one cancelled without a fill |
| An order of 1.0.14's, or any older one, that changes now | Its last update, which is the book's timestamp, is as new as the lost order's | Not taken, by when it was placed |
| An order 1.0.14 or an earlier run of the app lost | Which rows were answered then is not known | Unconfirmed |
| A part fill | | Found |
| A book read that was refused | | Says nothing; read again |

Two cases cannot be told from the book. Both need a book that shows no tag of
OpenAlgo's, and a lost order that never arrived, ended without a fill, or came
into the book more than a second after it was sent:
another program placed the same order through the API, without a tag, within
the same minute; or the trader placed it by hand and the member reports its own
app's orders as an API's.

The log says which way an order was found ("by the tag it was sent with", "by
its details, as the book shows no tag").

## The caller goes away, a quit, a crash

- **The caller goes away** (a closed page, a script that gave up, nginx passing
  a disconnect on). axum drops a handler whose caller disconnected, at
  whatever `await` it stood. `server::run_to_end` runs every request in a task
  the app owns, so its orders are sent and recorded; the caller's leaving ends
  only the wait. HEAD, OPTIONS and `/socket.io` are left out, and a streamed
  body ends with its reader. The tunnel's server already did so
  (`server/tunnel/serve.rs`).
- **A quit** begins nothing new and lets what sends orders finish
  (`services::lifecycle::drain`, called by `AppState::shutdown`): the requests
  that may change something, the exits of a strategy (a square-off at its
  second leg, a stop loss, a pending stop the reconciler or a fill just
  released), a pass over the order book, an OpenScript batch, the Chartink
  order at the broker. They share one deadline of 18 seconds, while the bus
  and the sandbox still run; what is left then is ended. Meanwhile no
  strategy, schedule or Flow trigger starts anything, and a trigger is not
  spent; a square-off already due is still sent. The scalping stops protect
  until the others are done: a stop reached meanwhile sends its exit. Then no
  exit begins, and one on its way sends every order of a split and records
  each answer (`RiskMonitor::finish`). Prices and a book still being read are
  not waited for. 18 seconds, because a server's stop has 35:
  the market data feed (5) and the server (5) before it, and Flow (4) and the
  bus (2) after it, have limits of their own.
- **A crash.** A strategy order is written as `pending` before it is sent. A
  row that is still `pending` without a broker id at the next start may have
  reached the broker: `StrategyModule::doubt_unanswered` marks it
  `unconfirmed`, and the reconciler looks for it. It is never sent again. It
  is settled as "not placed" only as the next section says: in Live an exit
  when the position is still whole, an entry only on the day it was sent. A
  panic is such a crash in a released build
  (`panic = "abort"`).
  **Where the broker's order book shows our tags** (`reports_order_tags`:
  Zerodha, Angel One, Kotak and the XTS brokers), such an order is not
  recognised: the adapter makes the tag as it sends, it is stored only with
  an answer, and a row with a tag OpenAlgo does not know is never taken for
  its own. The order stays held under Unconfirmed Orders on the Health page
  until the trader has checked it with the broker. The same is true of an
  OpenScript order cut off by a crash (`trading/runner/store/unconfirmed.rs`).

## When the book does not show it (P0-3)

- **Sandbox**: absent from 4 reads over at least 20 seconds, it was not
  placed; the claim is released. For a stop's exit the reads count from its
  answer on, because a sandbox order is recorded only once it has a price.
- **Live**: never released on absence alone. The claim is held, a critical
  alert is raised once (Health page, and a strategy event), and the order is
  listed under Unconfirmed Orders on the Health page
  (`GET /health/api/held-orders`). It is released when the trader marks it
  not placed there ([below](#what-not-placed-is-checked-against)), or
  automatically only with corroboration: absent for 10 minutes, no working
  order of the same instrument and side that nobody owns, no matching trade
  in the trade book, and the net position exactly what the owner had before
  sending (`Unconfirmed::net_before`; an owner that does not know it never
  releases automatically). Owners decide through `AbsenceTracker::judge`.
- **A strategy's Live entry of an earlier session** (the 03:00 IST boundary)
  is never released automatically: the day's books start empty and shares
  bought for delivery have moved to the holdings, so a flat net is also what
  an entry that filled looks like. It stays held, and the Health page asks the
  trader to look in the positions and holdings.
- **Another account's books settle nothing.** Saved keys can be changed while
  nobody is signed in, so the session a book was read through
  (`BookSnapshot::session`) may not be the one a strategy run or a scalping
  stop was opened on. Its orders are then neither matched, folded nor judged,
  and stay listed, until its own account is signed in
  (`LiveOwner::refusal`; OpenScript rows compare their `Destination`). An
  unconfirmed order of the scalping page records no account, so another
  account's identical order can still be taken for it; it is never released
  without the trader.
- **A scalping exit the broker accepted** that the order book no longer
  shows is judged the same way, so it is never left working silently. Exit
  orders placed before the current session (the 03:00 IST boundary) are
  ended when the monitor starts.

### What "Not placed" is checked against

`POST /health/api/held-orders/not-placed` calls
`OrderOwner::confirm_not_placed` under the reconciler's pass lock, after
reading the order book and the trade book once more. An order that may be it
(`may_be_placed`), a trade that fits, or a book that cannot be read keeps the
order held.

Before the books are read, it is refused while the order's request has not
been answered (`OrderOwner::not_placed_refusal`): an order is held after 20
seconds and a request may take 30, so the order could arrive after the
trader's word and a second one be sent beside it. Two owners know an order
before its answer: a scalping exit, a stop's or a Close's
(`Inner::on_their_way` in `scalping/monitor`), and an OpenScript order approved in the Action Center
(`AppState::approvals_on_their_way`; its record says `submitting` also when
there was no definite answer, so the record alone does not tell). The others
mark an order unconfirmed only once it is answered. Neither mark outlives its
task or the app. "Not placed" is refused as well for an approved order that
the broker accepted and that its run has not taken over yet.

In the order book:

- **The order's tag is known**: a row that shows a tag is told by it, whatever
  its details say. A tag that came with an answer after the order was held
  counts too.
- **The order's tag is not known**: a row nobody owns that has the order's
  details may be it, whatever tag the row has. The tag is not known when the
  app stopped before it was kept, and for a stop's exit that the broker
  accepted and that later left the book (an accepted answer keeps no tag).
- **A row whose time cannot be read** may be from any time, so it counts,
  though it is never taken for the order.
- **A row with a tag that was rejected, cancelled or expired** before any of it
  filled does not count by its details: nothing of it works, whichever order it
  is. One that filled in part counts, and so does one with the order's own tag.
  A fill that the order book leaves out is seen in the trade book. Such a row
  without a tag counts, because at HDFC Sky, HDFC Securities, 5paisa and Nuvama
  a refused cancel reads as rejected (the web's word) while the order works on.
- **An XTS row judged to be another order** never counts.

## One sender per scalping position

A stop's exit and the trader's Close are two ways to send the same order. Each
used to read the position book and send what it showed, and the book is a few
seconds behind, so a stop hit just after a Close (or a second Close) sold the
position twice and left the opposite one open. Now both go through the scalping
monitor (`scalping/monitor`):

- **One claim per position** (mode, exchange, symbol, product), taken under the
  lock that checks it (`closing::Claim`). A stop hit while a Close is being sent
  sends nothing; a Close meeting another sender is refused with 409 and told
  who is at work. Only a stop that has sent nothing yet, because it still reads
  the position book, gives way to a Close (`Claim::begin`). Every read of that
  book ends after 5 seconds (`closing::in_good_time`).
- **One record** (`ExitAttempt`, on the position's row in `scalping_sl_state`):
  every exit order is written to it before it is sent, whoever sends it. The
  row outlives the stop, so a removed stop, one saved again and a restart still
  know the orders. How much may be sent is the smaller of what the record has
  left and what the position book shows less what still works (`attempt::due`).
  One rule counts every order in it, an order from the page placed while the
  exits are followed included: one that takes from the position counts from the
  moment it was accepted, one that adds to it once it is filled.
- **An order without a definite answer** holds the position: a Close is refused
  until the order book settles it, and the trader is told after 10 seconds
  (`telling::tell_unanswered`, on a timer, so also while the order book cannot be
  read) and once more when it is settled.
- **Two orders in the book that could be the unanswered one** are told apart by
  nothing. The exit is held (listed under Unconfirmed Orders) until every one of
  them has filled: then it makes no difference which one it was, and the first is
  taken (`matching::filled_alike`). A stop saved meanwhile for a new position
  says at once that it does not fire yet. "Not placed" stays refused while such
  an order is in the book.
- **The record ends** when the position book shows what the orders left, or 45
  seconds after the last of them ended, when the book can be read then. It never
  stays beside a stop as proof about a later position; only one whose orders took
  nothing does, so that a stale zero is not believed. A pass reads the position
  book once for all of them. A stop saved while an exit was on
  its way is for a position these orders say nothing about: it is cleared only
  after 30 seconds of a zero position.
- **A record that ended is remembered for a minute** (`Inner::last_closed`): a
  Close that cannot read the position book goes by the row that was pressed, and
  that row may be from before the exit.

**What the trader is told** is one event, `Event::ScalpingStop`, once per cause
(`Inner::alerted`), and once more when it is over. Three subscribers carry it: a
message on every page, the alert channels, and the Health page. The monitor
publishes and never waits, so a database that cannot be written holds none of
the first two back.

These ask for the same claim:

| Way to close | How |
| --- | --- |
| Stop, target, trailing stop | the monitor |
| Close on a row, Close All and F6 on the scalping page | `scalping/service/closes.rs` |
| Close on the Positions page and in the terminal's dock | `ui_order_service::close_position`, for a position with a scalping stop or exit orders under way |
| Flow's Close Positions node with a symbol | `order_service::close_one_position`, the same |

**These do not**, as on the web (#2909, "Not changed"). Each reads the position
book, or is given a quantity, and sends without asking the monitor, so used
within the seconds a stop's exit or a Close is on its way it can sell a position
twice:

- `/api/v1/closeposition`, Close All on the Positions page and in the dock,
  Telegram's and WhatsApp's close-all, Flow's Close Positions without a symbol,
  the Agent's and MCP's close-all: the broker's own close-all, or the adapter's
  over the whole book.
- Any order with a quantity of its own: `/api/v1/placeorder`, smart, basket and
  split orders, chart and order-ticket orders, the scalping page's Sell key, a
  strategy, an OpenScript run, an order placed at the broker.

The stop's side of it is safe afterwards: a position that turned the other way
is never closed by a stop set for the old one (the trader is told), and a flat
one is cleared. An entry from the scalping page during an exit is followed in
the same record, so the new position is protected as soon as the order book
shows the entry filled; one placed elsewhere is protected once the position book
has shown the old position closed, or 30 seconds after the exit ended.

The sandbox's square-off reads and closes under the position's lock, and an exit
that no longer reduces a position is refused there.

## Per adapter

Marked: the readable refusals the adapter reports as `Refused`. Uncertain:
the answers it reports as uncertain on purpose. Lost-reply tests (503,
cut-off 200, 200 without an id, plus one readable refusal) are in
`tests/it/broker_order_outcomes.rs` where named.

| Adapter | Marked refusals | Uncertain on purpose | Client tag |
| --- | --- | --- | --- |
| zerodha | Kite error envelope on a non-5xx | success with no `data`; tagged answers | per order, read back; a lost reply looked up by it for 2 s |
| angel | `status: false` on a non-5xx | ambiguous replies | per order, read back |
| aliceblue | the two refusal answers | success without an id | constant |
| arrow | error envelope on a non-5xx | success without `orderNo` | none |
| coindcx | a 4xx with a readable answer, or a 2xx whose body carries an explicit failure (the web's refusal over 200); a stop on spot, an option, a symbol not in the master, before sending | 5xx, a 403 web page, a 2xx without an id or an explicit failure; none is sent again (only a plain 429 is) | none |
| definedge | non-success body on a non-5xx | success without an id, unreadable answer | none |
| deltaexchange | `success: false` on a non-5xx, 403 IP block, spent quota | success without an id, undecodable `result` | none |
| dhan | error body on a non-5xx | 2xx without `orderId` | none |
| firstock | failure body on a non-5xx, plain-text rate limit | success without `orderNumber` (tested) | constant |
| fivepaisa | `Status` non-zero, error answers on a non-5xx | success with no or zero `BrokerOrderID` (tested) | constant |
| fyers | error envelope on a non-5xx | success without an id | constant |
| groww | readable refusal on a 2xx or 4xx (not 429) | 5xx, unreadable 2xx, success without an id | per order, not read back |
| hdfcsecurities | error envelope on a non-5xx, connection never opened | transport failure after sending, success without an id | none |
| hdfcsky | refusal on a non-5xx; LTP read is `before_send` | success without `oms_order_id` | per order, not read back |
| iiflcapital | refusal on a non-5xx | throttle on a write, unreadable answer, success without an id | none |
| indmoney | readable refusal on a non-5xx; quote read is `before_send` | "no order number", unreadable answer, success without an id | none |
| kotak | `stat` not Ok on a non-5xx | success without `nOrdNo`, unreadable answer | per order `ig`, read back (`GuiOrdId`); a lost reply looked up by it for 2 s (`tests/it/broker_kotak_recovery.rs`) |
| motilal | FAILURE envelope on a non-5xx; quote read is `before_send` | success without `uniqueorderid` | none |
| mstock | `status: false` on a non-5xx | success without an id, empty answer (tested) | empty |
| nubra | non-2xx on a non-5xx, repeated 429 | 2xx without `intentOrderId` (tested) | constant |
| paytm | error envelope on a non-5xx | 5xx, unreadable 2xx, success without a number (tested) | none |
| pocketful | error envelope on a non-5xx; client id and LTP reads are `before_send` | success without an id | none |
| samco | Failure on a non-5xx; MPP quote is `before_send` | empty or unreadable answer, Success without `orderNumber` (tested) | none |
| tradejini | `s` not ok on a non-5xx | `s: ok` without an id (tested) | none |
| upstox | error envelope on a non-5xx, 429 | non-JSON on a 2xx, 5xx | constant |
| noren family | `stat` not Ok on a non-5xx; MPP quote is `before_send` | Ok without `norenordno` | constant |
| xts family | error envelope on a non-5xx | `type: success` without `AppOrderID` (tested) | per order `orderUniqueIdentifier`, read back (`OrderUniqueIdentifier`; the constant the web sends counts as none) or, where the member leaves it out, [told by the order's details](#xts-a-member-that-may-not-return-the-tag); a lost reply looked up for 2 s, one read a second for all lookups together, Symphony's documented rate for the order book (`tests/it/broker_xts_recovery.rs`, `tests/it/broker_xts_lost_orders.rs`) |

Next: per-order tags read back for Upstox, Dhan (`correlationId`), Fyers,
Groww and HDFC Sky.
