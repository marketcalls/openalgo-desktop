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
- **A status that is no answer taints the placement**: a server error (5xx),
  a timeout (408, and 499, a gateway's word for one) and a redirect.
  `http::read_json` (and adapters with their own transport) hand every answer
  to `outcome::note_answer` as the broker sent it; a `refusal` after such a
  status in the same placement stays uncertain, so an error body on a 5xx
  never reads as "not placed". A session error
  (`AppError::Auth`) after a 5xx in the same placement is uncertain too
  (review P2-4: XTS, Noren, Firstock, HDFC Sky, Motilal, HDFC Securities
  and Upstox read a session error from the body whatever the status);
  `outcome::placing` settles it before returning, and the wire keeps the
  session error's 403.
- **An error that may belong to a placed order is no refusal.** Brokers have
  answered an error for orders they had taken. `outcome::answer` (web
  `utils/order_outcome.py`, openalgo#2909) reads the answer a `refusal` comes
  from, in the broker's own words, and leaves the order uncertain when they
  say that it may exist ("order already exists", "check the order book",
  "status not known"; Angel One AB1004, AB2000 and AB2001, IIFL Capital and
  Alice Blue EC003, Groww GA003, Dhan DH-908 to DH-910), only that something
  broke ("Something went wrong", "timed out", "try again later"), when they
  give no reason, or when nobody can read them. A stated reason stays a
  refusal: margin, price band, product, a closed market, too many requests.
  This is one check for every adapter, applied inside `refusal`; an adapter
  adds nothing of its own, except that a new transport must call
  `note_answer`. A bare code tells nothing where a broker uses it for
  refusals too: Fyers' -99 and Upstox's UDAPI100500 go by their text. Both
  directions are tested for each adapter in
  `tests/it/broker_unclear_answers.rs`.
- **A success status (2xx) is a refusal only with the broker's explicit
  failure marker.** `outcome::not_accepted` decides an answer without an
  order id: 5xx, 408, 499 and 3xx uncertain, any other 4xx refused, 2xx
  refused only when the adapter read a failure status or error field; `{}`,
  `null` or a body without the success marker are uncertain.
- **Steps before the send do not count against the order.**
  `outcome::before_send` wraps a quote read for market protection, a
  client-id lookup and similar: its failure is a refusal (nothing was sent)
  and what it was answered does not count for the order. Firstock's and
  5paisa's MARKET price quotes run there too (review P2-3).
- **A rate limit (429) on an order is a refusal**: the broker turned it
  away before processing (Groww, INDmoney and the shared `read_json`), and so
  is a 403 that says so (Angel One's "exceeding access rate"), unless the
  answer says that the order may exist. Firstock says it in plain text, on
  any status: that is a refusal too, and the request is sent once more after
  a second, unless the status is no answer (5xx, 408, 499, 3xx) or the text
  says that the order may exist.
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
reports the rest as not sent (the web keeps sending). An error the broker did
state, and only its words or a 408 leave open that the chunk was placed
(`UncertainOrder::stated_error`: "Something went wrong"), holds back nothing in
`/api/v1` and the options orders, as on the web; the reply still names that
chunk to in-process callers. 1.0.15 still held the rest back after an EC code
of IIFL Capital without an order number, and after Angel One's rate limit (429,
or 403 "exceeding access rate"), which is a refusal now. A Close on the scalping
page stops after either, as the trader decides about the rest; a stop goes on
with it, as each order is in the position's record
(`scalping::monitor::sending`). The event of a `splitorder` marks such a
chunk (`batch_order_service::UNCLEAR`, as on the web; the reply does not have
the mark), and its alert says that the order may have been placed instead of
"All orders rejected". The legs of a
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

**A refused cancel or change is not the order's end.** HDFC Sky, HDFC
Securities, 5paisa and Nuvama write it as the order's own status
("CANCEL_REJECTED", "Modification Rejected By Exch"), which reads as `rejected`
in the books, as on the web, while the order works on. Those adapters say so
beside the row (`TaggedOrder::still_working`, by the broker's own word), and
the reconciler reads it as `open`, or as `complete` once it has filled
(`BookOrder::from_tagged`): a stop's exit is not sent a second time, an
unconfirmed order beside it is not released, and a strategy's or an OpenScript
run's order stays working. How long each broker leaves that status on a row is
not documented, so an order that ended after a refused cancel may read as open
too, and nothing is sent for it then. Whoever waits for the order therefore
tells the trader once what to check. The scalping monitor holds the order for
the trader (`ExitChild::change_refused`, `change_refused_message`): it is told in
the stop's own notice and Health alert, listed under Unconfirmed Orders, and over
when the trader marks it as not placed or when the position book has shown for 30
seconds that nothing is left of the position it was sent for
(`RiskMonitor::end_hidden_orders`). A strategy and an OpenScript run cannot be told
that it ended; they say what to check (`refused_change_message`) in an alert for
each order, a strategy also as the critical event `order_change_refused` and a run
in its log. They follow it as working through every way they learn of an
order: that book, their own read of one order (`OrderGateway::order_status`),
and a pushed or polled update, which carries the mark beside the broker's word
(`OrderUpdate::still_working`; Nuvama pushes, 5paisa is polled, the HDFC
brokers send none). An order that is itself rejected after such a refusal keeps
the same word in 5paisa's book, so its polled update is not sent again and the
reconciler brings its end. `/api/v1/orderstatus`, the books, the WebSocket and
page events and Flow keep the web's word, `rejected`.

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
  The net position (`Corroboration::net`) counts a carried derivative under either
  word for it: see "One word for a carried position" below. It is not known, and so
  nothing is released automatically, when a position on the order's exchange is in a
  contract that the contract list does not have: that row may be the order's.
- **An order's own number is proof, whoever knows it.** The scalping monitor also
  judges orders the broker had accepted, and every owner is asked which orders are
  its own, so such an order's number is among the known ones.
  `Unconfirmed::order_id` says which number is its own: a row or a trade with it is
  this order's, and only those of *other* known orders are left out. What the owner
  has counted already (`Unconfirmed::filled`) says nothing new, more than that does.
  How much a trade says is not its public `quantity`: see "What a trade row proves"
  below. An order that filled in part is never released automatically: its fill
  moved the position already. A trade that names no order, or a number that nobody
  knows (5paisa gives the exchange's, IndMoney does while its order book does not show
  the order), counts by its contract, side and time, and what it leaves out does not
  speak against it: see "What a book leaves out" below.
- **"Whose is it?" may have no answer.** `OrderOwner::owned_among` answers an
  error when an owner's saved orders cannot be read, and an owner may panic.
  `owners::owned` then says that it is not known, and both readers take the
  careful side: no placement is matched to any order of that book
  (`BookSnapshot::owned`), and no order or trade of it is left out as another's.
  A read of which that is not known never releases an order (in Sandbox it does
  not count as a miss; in Live the trader is asked), and "Not placed" is refused
  with "Nothing was changed. Try again." After a sign-in a pass can come before the
  scalping monitor has read its records back: it then reads the saved ones for the
  answer, so that a strategy's lost order is not taken for one of the page's.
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
  unconfirmed order of the scalping page that a version before 1.0.16 recorded
  names no account, so another account's identical order can still be taken for
  it; it is never released without the trader.
- **What the trader reads of a held order** says why it is held
  (`held_message`): that the order book does not show it, or that its part of the book
  was not read. In the second case they are told again once a book that was read does
  not show it (`AbsenceTracker::hold_until_read`). An OpenScript order from before the
  account was recorded, which the trader marks as checked, gets a last look at the book;
  when that is not whole, nothing changes (`Runner::dismiss_unowned`).
- **A scalping exit the broker accepted** that the order book no longer
  shows is judged the same way, so it is never left working silently. Exit
  orders placed before the current session (the 03:00 IST boundary) are
  ended when the monitor starts.

### What a trade row proves

The `quantity` of a trade-book row is the web's, and at some brokers that is the
whole order's on every row: one row for 65 of 130 reads 130. So an adapter also
says what the row itself has traded (`Trade::traded`, `brokers/types/traded.rs`).
It is not on the wire: `OrderGateway::trades` puts it beside the row, as `fill` or
`filled_so_far`, for the checks of the reconciler and the scalping monitor alone,
and `/api/v1` and the pages keep the web's row.

| `Traded` | Meaning | Brokers |
| --- | --- | --- |
| `Fill` | What this row alone traded; the rows of an order add up | Noren (`flqty`), XTS (`LastTradedQuantity`), Angel One, Arrow, CoinDCX, Delta Exchange, Firstock, 5paisa, Groww, HDFC Sky, Motilal Oswal, Rupeezy, Samco, Tradejini, Zerodha, Sandbox |
| `SoFar` | What this row traded, or all that its order has by then: the broker's documents do not say which, so the rows are not added up | Alice Blue, Definedge, Dhan, Fyers, HDFC Securities, IIFL Capital, IndMoney, Kotak Securities, Nubra, Nuvama, Paytm Money, Pocketful, Upstox |
| `NotTold` | Nothing | mStock, Sahi, and any row without the field its broker names the fill in |

- **An order has filled** (`Corroboration::shows_filled`) when its rows come to
  exactly its quantity: the sum of the fills, or the largest single row where one
  of them is not a fill.
- **A trade is news** (`Corroboration::trade_seen`) when its rows can come to more
  than the owner has counted. There the public quantity stands in for a row that
  says nothing, as it is never less than what has traded.

### What a book leaves out

A book or a row that leaves something out is never the reason to call an order not
placed.

- **A part of a book that was not read.** IndMoney reads its trade book in three
  calls, Groww its orders, and through them its trades, in two, and HDFC Sky its
  orders in two, those that rest and those that ended. The pages show
  what was returned, as on the web. The checks read the books through
  `Broker::orders_as_proof` and `Broker::trades_as_proof`, whose answer
  (`Proof`, `brokers/types/proof.rs`) names the exchanges that were not returned. An
  order of such an exchange is not judged absent (`BookSnapshot::leaves_out`), a trade
  of it counts as seen for a release without the trader, and "Not placed" answers that
  the book could not be read. Orders of the other exchanges are settled as usual, so an
  account without F&O is not held up. At HDFC Sky an order of any exchange may be in
  either list, so without one of them no exchange was read; an order that the other
  list shows is still followed. CoinDCX's books are not whole when an answer
  about spot orders has no list, or when a day has 500 spot trades, as many as one read
  shows. Delta Exchange's are not while the first page of a list, all that is read, does
  not reach back past today's rows (see "The day of a venue that never closes" for what
  is left), and Nubra's are not when a group of its orders is
  something else than a list or `null`. IndMoney's position book names its unread
  segments the same way (`get_positions_and_unread`). It is not on the wire. One read
  is not covered: Groww and Rupeezy stop after 10,000 orders of a day and do not say so.
- **A detail that a row does not have.** A row speaks against an order only with a
  symbol, an exchange or a side that is another (`matching::names_another`), another
  quantity, or a time before the order was sent. An empty
  one, or a side that is neither buy nor sell, does not, and a symbol without an exchange
  is the broker's own word for it. An order row without a number or a quantity counts as
  well (`matching::may_be`), but no order is ever taken for such a row: that needs all of
  them (`matching::same_order`), the product and the price type. Those two find an order
  and never speak against one: an adapter that finds none, or a word it does not know,
  may show the web's default.
- **A contract that the contract list does not have** is the broker's own word, or what
  the adapter made of a row that leaves something out: mStock's trades show the
  underlying (`NIFTY`) when they have no `SEC_ID`, and Paytm Money's rows the number of a
  contract that is not in the list. `AppGateway` takes the exchange out of every such row
  of the checks, at every broker, so that it names no contract.
- **A time.** `compare::row_time` reads a row's time as India's, unless it says its
  offset. Nubra's times are in UTC, and so are 5paisa's when `/Date(...)/` has no offset;
  the pages show them without saying so, as on the web, and as proof they keep the
  offset. For Nubra the proof has the time the order was sent (`intentCreatedAt`), where
  the page has that of its last change. A date before 2000 (`0001-01-01`, 1970, 1980)
  stands for none.
- **The day of a venue that never closes.** The pages of Delta Exchange and CoinDCX show
  today in IST, as on the web. As proof their books go back 24 hours
  (`brokers::common::book_span`): an order that filled at 23:59:50 is not missing at
  00:05. A row whose time cannot be read is kept as well. Two limits stay. With more
  than one page of ended orders or trades in 24 hours at Delta Exchange, one of
  yesterday that is older than the page's last row is not seen; asking for a page that
  reaches back 24 hours would hold every order of a busy account for ever. And with 500
  spot trades in 24 hours CoinDCX's books are not whole, so the trader is asked.
- **A detail that the adapter fills in.** For the web's rows some adapters put a value
  where the broker sent none. As proof the row keeps it empty:
  - Tradejini reads a missing side as SELL.
  - IndMoney takes a trade's side from the order book and guesses an exchange from the
    scrip code. A trade whose order is in the order book gets that order's own number, so
    that it is known to be another's.
  - mStock, Paytm Money and HDFC Securities give NSE and BSE for derivatives too, and
    tell them apart by an instrument type, without which the row reads as a share. An
    mStock share's order has none; the contract list knows it by its name.
  - An option of HDFC Securities without Call or Put reads as a future.
  - Nubra reads a missing `deliveryType` as MIS, and without `derivativeType` finds the
    contract by its name, which may be the share's.
- **Under the order's own number** a row that leaves its contract or side out still
  proves the fill (Rupeezy's short rows); one that names another does not. Without its
  contract its quantity may be in lots, so outside NSE, BSE, NFO and BFO
  (`matching::in_units_everywhere`) it proves only that there was a trade, and is not
  another quantity either.

"Not placed" has an answer of its own for trades that leave their contract or side out, or
are in a contract that the contract list does not have (`TRADE_MAY_MATCH` in
`order_reconciler/held.rs`): it says so, and the ways on. The order is another's once the
order book shows that one, or the trader waits until the books no longer show the trade, or
manages the position at the broker. The answer about a row of the order book
(`ORDER_MAY_MATCH`) names what it can be in the same way: this order, a row that leaves
something out, or a contract that is not in the list.

### One word for a carried position

Off NSE, BSE and CRYPTO, NRML and CNC are one position, the carried one, and MIS never
is (`brokers::common::mapping::position_product` and `same_product`; on the pages
`src/lib/positionProduct.ts`). An order goes out as NRML, and Nubra, whose API has one
word for both, shows its position, orders and trades as CNC. Whatever matches a position
to an order, a stop, a strategy's leg or a request compares by this word:
`Broker::position_key` and `get_open_position`, the scalping monitor's `leg_position`,
`matching::same_order`, `Corroboration::net`, the OpenScript runner's net,
Flow and the strategy pages. What `/api/v1/positionbook` and the Positions page show stays
the broker's word, as on the web. On NSE and BSE a CNC share is a delivery and NRML does
not exist, and on CRYPTO a CNC row is an owned coin beside NRML derivatives, so there the
words stay apart.

`/api/v1/openposition` answers for the row's own word, as the web does, and for NRML also
the row that its broker shows as CNC. A question for CNC is not answered with an NRML row:
at every broker but Nubra it stays 0, the web's answer.

### A broker with one product for F&O

Motilal Oswal takes MIS, NRML and CNC on F&O as `NORMAL`, carries all of it and shows it as
NRML (the web's mapping, kept). `same_product` does not make MIS the carried one because of
that. The adapter says it: `Broker::book_product` names the product under which the
broker's books show an order that was sent with another one. It is the same product
everywhere else. In Live these ask for it, through `OrderGateway::book_product`:

- `Broker::position_key`, so that an MIS and an NRML smart order of one contract wait for
  each other;
- `BookSnapshot::find`, `either_one` and the net position in `AbsenceTracker::judge`: a
  strategy's MIS entry without an answer is found in the order book, and is not released
  while its position is open;
- the OpenScript runner's `Listed::of`, so that a Stop finds and closes what an MIS run
  holds;
- every leg of the scalping terminal, so that a Close, a stop and the list name the one
  position, with one claim. An MIS order of the page is refused before it is sent
  (`scalping/monitor/one_product.rs`), and a stop that an earlier version saved on MIS is
  removed and told of.

`/api/v1/openposition` and Flow answer 0 for MIS there, as the web does.

### What "Not placed" is checked against

`POST /health/api/held-orders/not-placed` calls
`OrderOwner::confirm_not_placed` under the reconciler's pass lock, after
reading the order book and the trade book once more. An order that may be it
(`may_be_placed`), a trade that fits, a book that cannot be read, or an owner
that cannot say which of these orders are its own keeps the order held.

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

- **The order's own number is known** (an accepted order that left the book): the
  row with it is this order. It counts, unless it was rejected or cancelled, or a
  change of it was refused, with no more filled than its owner knew: that is what
  the trader was asked about.
- **The order's tag is known**: a row that shows a tag is told by it, whatever
  its details say. A tag that came with an answer after the order was held
  counts too.
- **The order's tag is not known**: a row nobody owns that names no other
  contract, side or quantity may be it, whatever tag the row has. The tag is not known when the
  app stopped before it was kept, and for a stop's exit that the broker
  accepted and that later left the book (an accepted answer keeps no tag).
- **A row whose time cannot be read** may be from any time, so it counts,
  though it is never taken for the order.
- **A row with a tag that was rejected, cancelled or expired** before any of it
  filled does not count by its details: nothing of it works, whichever order it
  is. One that filled in part counts, and so does one with the order's own tag.
  A fill that the order book leaves out is seen in the trade book. Such a row
  without a tag counts, because "rejected" is not that certain at every broker:
  a refused cancel may be shown that way while the order works on. At HDFC Sky,
  HDFC Securities, 5paisa and Nuvama such a row reads as open.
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
  The orders of the page's Buy and Sell keys are in it too, written before they
  are sent (`monitor/placing.rs`), and one rule counts them all: an order that
  takes from the position counts from the moment it was accepted, one that adds
  to it once it is filled.
- **The position before the first order** of a record comes from the last read
  of the position book, whoever made it: the page's list (`positionbook_on`), a
  stop, a Close or the reconciler (`monitor/reads.rs`). It is used only when it
  has ended, is less than 30 seconds old, went through the same session, and began
  after the last order of the contract ended, whoever placed that one. Otherwise
  the book is asked before the order, for at most half a second: an answer that
  comes after it may show the order's own fill. Without one the record says that
  it does not know it (`net0_unknown`), and then only the book, less all that was
  sold, is gone by.
- **While the order book cannot be read** (`OrderOwner::book_unread`,
  `monitor/blind.rs`) an accepted order holds the position. The position book alone
  settles it: filled once it has shown for 30 seconds just what all open orders
  leave, each of them accepted at least 30 seconds ago; over once the position they
  were to close has been gone for 30 seconds. Orders on both sides may leave the
  same when all of them have filled and when none has: a Close that rests and a Buy
  that was rejected would then let the stop sell what the Close is selling. For them
  alone the trade book is read, at most once a pass (`by_trades`): an order has
  filled when the trades under its own number come to exactly its quantity by what
  each says it traded, a row listed twice counted once. A part, a row that names
  only the order's quantity, a book that is late, unreadable or empty, and one that
  names the exchange's number (5paisa) prove nothing, and at Groww, IndMoney, Nubra,
  Paytm and Sahi the trades are read through the order list that cannot be read
  then. Without that proof the position book settles only one side, when it has
  shown for 30 seconds what all orders of that side and none of the other leave
  (`by_position`). The position book does not say whose trade it was, so one made by
  hand at the broker, or by a strategy, Flow or `/api/v1` in the same contract, can
  stand in for the fill of an order that still rests: the message asks the trader to
  cancel that order first. "Over" is only for orders that take from what the ended
  orders left: from flat an order opens a position, and a book at zero says only
  that it has not filled yet. A missing row settles nothing, and an order without an
  answer is never settled like this. Meanwhile the row says which order its stop
  waits for (`waits_for`) and the trader is told once per order, and again when it
  holds back the stop of a new position. A record stays held until the order book is
  back when the position book never shows for 30 seconds what its orders leave (one
  filled in part, or one was rejected or cancelled and the trader traded on before
  that), and when the position before it is not known. A book at 0 for 30 seconds
  after an accepted Close ends the orders before it only when together they cannot
  turn the position. When more was sent to close it than was held, one that rested
  before the Close can rest still, the Close having filled first, and it would sell
  the next position. A Live order without an answer is on the Health page from there
  (`AbsenceTracker::hold_unread`), and its absence is counted from the first book
  that misses it.
- **The predefined levels travel with the order** and stay on it in the record
  until its last order has ended (`monitor/predefined.rs`, `verdict`): the stop
  is set for a side that is proven to be held, by the order's own fill or by the
  position book, and at once only from a proven flat position. The position book
  proves it only with a position that neither what was held before nor another
  order explains, as it can be from before the order. The latest order on the side
  that is held has its stop in force: when an order still open turns the position
  back, that order's own stop is set. An order that only takes from the position
  sets nothing. A stop the trader saved meanwhile for the
  same side stays. One for the other side than the fills left, or for a position
  they have closed, is refused (409, `stop_for_old_side`) until the position book
  had its 30 seconds: it was set on a row from before them. A Close or a stop that reads the position book first
  decides about levels still open, and a record with undecided levels is never
  replaced by a new one.
- **An order without a definite answer** holds its own quantity: a Close and the
  stop send what is held beyond it (`attempt::due`), also the part of a split Close
  that was never sent. The answer to such a Close is a 409 that says what was sent
  and what is in doubt (`closing::left_in_doubt`); with nothing left to send it
  names the order and the way out (`unconfirmed::way_out`: the order book, "Not
  placed" on the Health page, the broker's app). The trader is told after 10 seconds
  (`telling::tell_unanswered`, on a timer, so also while the order book cannot be
  read), again after 5 and 15 minutes with what the position book shows
  (`unfinished::remind`), and once more when it is settled. That includes an order
  of the Sell or Buy key when it takes from the position (`Inner::page_order_late`),
  and it is told at once when the price reaches the stop
  (`Inner::page_order_unanswered`).
- **One rule says what the stop sends and what the trader is told**
  (`ExitAttempt::free`): what the position may still hold once every open order that
  takes from it has filled. `due` sends that, and `waits_for`, the messages and the
  row are read from the same number, so none of them can say something else. With the
  position before the first order unknown, the position book is taken to be behind
  every order that took from it, so the stop waits rather than sell twice, and says
  which order it waits for. The position before is not worked out later from a read
  that may be late. `monitor/sequence_tests.rs` plays every sequence of up to three
  orders through three rules: never more sent than held, protected or told, and the
  last word is true.
- **The rest can fall to nothing without another order.** An order for 130 of 260
  whose answer was lost leaves 130 while the position book shows 260. Once that
  book shows 130, it says the same when the order has filled and when somebody else
  sold them and the order still can, so `free` is 0 and the stop sends nothing until
  the order is settled. A message about such an order says how the position stands
  beside it (`Alert::leaves`, a `Rest` made by `Inner::rest`; the sentences are
  `Rest::says`), the monitor remembers the last one of each position
  (`monitor/rest.rs`, `Word`), and when it has been otherwise for 10 seconds
  the trader is told how it is now (`Inner::rest_changed`). The
  position book is read for this only when it is read anyway: by the page, when the
  stop is hit, and in every pass without an order book. (1.0.15 sold what the
  position book showed: the 130 once it had caught up, and all 260 before that, with
  130 held.)
- **How a position stands is asked in one place** (`Inner::rest`): gone only when the
  position book shows 0; on the other side when it shows that, with the quantity and
  that no stop protects it; not known when the position before the orders is not known
  and no book has shown one. A position book that is only behind the fills known here
  is not believed (`is_behind`). The side is then the one shown, and `free` is asked
  for that side, as `due` does when it sends.
- **A stop that cannot send is not said to protect** (`monitor/idle.rs`, `Inner::idle`):
  no session or another account (`RiskMonitor::ask_who`, asked outside the monitor's
  lock), a position book that no read has got for 10 seconds or that left the exchange
  out (`Reads::is_unread`), and no prices (`Inner::streams`, or a price of the last 2
  seconds). It decides only what is said: `exit_blocked` and `close` decide what is
  sent. A leg whose record could not be read back has no order here, so none of these
  sentences is made for it.
- **What the row says of an exit** (`exit_state`, `exit_message`, the web's names)
  is read from the record and the last try (`monitor/unfinished.rs`), so a page
  opened later has it too. "Arm again" of the web is not carried over: here the stop
  goes on with the rest by itself, and with the part in doubt once it is known not
  to have been placed.
- **An order of a record that is over is still known.** Its number stays in
  `scalping_unconfirmed` (status `ended`) until the next trading day, so it is not
  taken for a later order of the same contract, side and size whose answer was
  lost, and its trade is no reason to refuse "Not placed". For the same reason an
  order that was in an order book read before the lost one was sent is left out
  (`BookSnapshot::seen_before`). That is known only for orders OpenAlgo has read in
  the order book while it was following an order: a pass reads the book only then.
  An order placed elsewhere while nothing was followed can still be taken for the
  lost one, when it has the same contract, side and size, was placed at about the
  same time, and the broker shows no tag.
- **An exit is overtaken by an order of the page** when the record's count of them
  (`ExitAttempt::pressed`, which only goes up) is not the one the exit was decided
  with, or when the record is gone. Counting the orders that are there missed a
  refused one that a new one had replaced.
- **Two orders in the book that could be the unanswered one** are told apart by
  nothing. The exit is held (listed under Unconfirmed Orders) until it makes no
  difference which one it was, and the earliest is taken (`matching::either_one`):
  when every one of them has filled, or when as many orders of the position look
  for theirs as there are rows. Until then it holds back what any order without an
  answer does (`free`): nothing when it adds to the position, its own quantity when it
  takes from it. What is told of an order held for the trader is made in one place
  (`monitor/held_orders.rs`): what happened to the order, and how the position stands
  beside it now. A stop saved meanwhile for a position that the order covers
  says at once that it does not fire yet. "Not placed" stays refused while such
  an order is in the book.
- **The record ends** when the position book shows what the orders left, or 45
  seconds after the last of them ended, when the book can be read then. After
  fills on both sides only the 45 seconds end it: a book from before them can show
  the same quantity by chance, and then another on its way there. The record then
  outlives its stop, which goes at once when these orders left nothing. It never
  stays beside a stop as proof about a later position; only one whose orders took
  nothing does, so that a stale zero is not believed. A pass reads the position
  book once for all of them. A stop saved while an exit was on
  its way is for a position these orders say nothing about: it is cleared only
  after 30 seconds of a zero position.
- **An entry and the stop on its leg** (`monitor/leftover.rs`): an entry is in the
  record from before it is sent, in turn with the record's writes, and no stop is
  removed while an order may still open what it protects, or until the position
  book had 30 seconds to show it. A removal that has begun ends before the entry
  goes. A stop whose position is closed and whose price is already passed is
  removed first, or the entry is refused; it is refused too while the orders that
  close that position are under way.
- **A stop the database does not let go of stays enforced** (`Cleared::Failed`): it
  would come back at the next start. It is tried again at each pass while its exit
  is followed, and the trader is told.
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
| Close on the Positions page and in the dock of Charts | `ui_order_service::close_position`, for a position with a scalping stop or exit orders under way |
| Flow's Close Positions node with a symbol, the Agent's close (also one approved in the Action Center) | `order_service::smart`, for every smart order that is a close of the whole position, the same |
| `/api/v1/closeposition`, Close All on the Positions page and in the dock, Telegram's and WhatsApp's close-all, Flow's Close Positions without a symbol, the Agent's and MCP's close-all | `order_service::close_all`: which positions the monitor manages is asked before the position book is read; those are closed by it, each of the others with an order of its own. They come from `get_held_positions`, so at Samco from both lists; one whose size is not certain is closed by the monitor too, and an exchange that was not read is named. Each of the others is read again under the position's lock, which a row's Close and a smart order take too, and closed as it is then. A page order that has filled and is not in the book yet is named (`RiskMonitor::may_be_unseen`). With none managed the broker's own close-all runs, as on the web |

The web's close-all does not ask (#2909, "Not changed").

**Orders with a quantity of their own do not ask**, here as on the web:
`/api/v1/placeorder`, smart, basket and split orders, chart and order-ticket
orders, a strategy, an OpenScript run, an order placed at the broker. Used
within the seconds a stop's exit or a Close is on its way, one of them can sell
a position twice. The scalping page's Sell key is counted in the same record, so
the stop and a Close do not sell what it is selling.

**The strategy book** (`monitor/shares.rs`): an exit that closes all of a
position, and a Sell of exactly what is held, carry the name `Scalping exit` and
are told as one close (`position.closing`) after their last order, so they end
what every strategy holds of it. A part that was refused, or has no number yet,
keeps its share. An exit after which a part may still be open is a trade of the
terminal's own and ends no share (`RiskMonitor::closes_all`): the position is
certain only up to a part (Samco's two lists), a part was held back that no order
is sure to close, or the book does not show a Buy of the page yet. An order without an answer is told once the order reconciler
finds it in the order book, with what it filled.

The stop's side of it is safe afterwards: a position that turned the other way
is never closed by a stop set for the old one (the trader is told), and a flat
one is cleared. An entry from the scalping page during an exit is followed in
the same record, so the new position is protected as soon as the order book
shows the entry filled; one placed elsewhere is protected once the position book
has shown the old position closed, or 30 seconds after the exit ended.

The sandbox's square-off reads and closes under the position's lock.

## Per adapter

Marked: the readable refusals the adapter reports as `Refused`, all of them
subject to the shared check above. Uncertain: the answers it reports as
uncertain on purpose. Lost-reply tests (503, cut-off 200, 200 without an id,
plus one readable refusal) are in `tests/it/broker_order_outcomes.rs` where
named.

| Adapter | Marked refusals | Uncertain on purpose | Client tag |
| --- | --- | --- | --- |
| zerodha | Kite error envelope on a non-5xx | success with no `data`; tagged answers | per order, read back; a lost reply looked up by it for 2 s |
| angel | `status: false` on a non-5xx, a rate limit | ambiguous replies; an error that may belong to a placed order is looked up by its tag first | per order, read back |
| aliceblue | the two refusal answers | success without an id | constant |
| arrow | error envelope on a non-5xx | success without `orderNo` | none |
| coindcx | a 4xx with a readable answer, or a 2xx whose body carries an explicit failure (the web's refusal over 200); a stop on spot, an option, a symbol not in the master, before sending | 5xx, a 403 web page, a 2xx without an id or an explicit failure; none is sent again (only a plain 429 is) | none |
| definedge | non-success body on a non-5xx | success without an id, unreadable answer | none |
| deltaexchange | `success: false` on a non-5xx, 403 IP block, spent quota | success without an id, undecodable `result` | none |
| dhan | error body on a non-5xx | 2xx without `orderId` | none |
| firstock | failure body on a non-5xx, plain-text rate limit (not on 5xx, 408, 499 or 3xx) | success without `orderNumber` (tested); an OCO (GTT) also on any answer that says neither yes nor no, a plain-text rate limit included, and it is never sent again | constant |
| fivepaisa | `Status` non-zero, error answers on a non-5xx | success with no or zero `BrokerOrderID` (tested) | constant |
| fyers | error envelope on a non-5xx, exit-all included | success without an id | constant |
| groww | readable refusal on a 2xx or 4xx (not 429) | 5xx, unreadable 2xx, success without an id | per order, not read back |
| hdfcsecurities | error envelope on a non-5xx, connection never opened | transport failure after sending, success without an id | none |
| hdfcsky | refusal on a non-5xx; LTP read is `before_send` | success without `oms_order_id` | per order, not read back |
| iiflcapital | refusal on a non-5xx, its error code (`EC` and three digits) in a 2xx without an order id (with one it is accepted) | throttle on a write, unreadable answer, 408, success without an id | none |
| indmoney | readable refusal on a non-5xx; quote read is `before_send` | "no order number", unreadable answer, success without an id | none |
| kotak | `stat` not Ok on a non-5xx | success without `nOrdNo`, unreadable answer | per order `ig`, read back (`GuiOrdId`); a lost reply looked up by it for 2 s (`tests/it/broker_kotak_recovery.rs`) |
| motilal | FAILURE envelope on a non-5xx; quote read is `before_send` | success without `uniqueorderid` | none |
| mstock | `status: false` on a non-5xx | success without an id, empty answer (tested) | empty |
| nubra | non-2xx on a non-5xx, repeated 429 | 2xx without `intentOrderId` (tested) | constant |
| paytm | error envelope on a non-5xx | 5xx, 408, an answer that cannot be read (a web page), success without a number (tested) | none |
| pocketful | error envelope on a non-5xx; client id and LTP reads are `before_send` | success without an id | none |
| samco | Failure on a non-5xx; MPP quote is `before_send` | empty or unreadable answer, Success without `orderNumber` (tested) | none |
| tradejini | `s` not ok on a non-5xx | `s: ok` without an id (tested) | none |
| upstox | error envelope on a non-5xx, 429 | non-JSON on a 2xx, 5xx | constant |
| noren family | `stat` not Ok on a non-5xx; MPP quote is `before_send` | Ok without `norenordno` | constant |
| xts family | error envelope on a non-5xx | `type: success` without `AppOrderID` (tested) | per order `orderUniqueIdentifier`, read back (`OrderUniqueIdentifier`; the constant the web sends counts as none) or, where the member leaves it out, [told by the order's details](#xts-a-member-that-may-not-return-the-tag); a lost reply looked up for 2 s, one read a second for all lookups together, Symphony's documented rate for the order book (`tests/it/broker_xts_recovery.rs`, `tests/it/broker_xts_lost_orders.rs`) |

Next: per-order tags read back for Upstox, Dhan (`correlationId`), Fyers,
Groww and HDFC Sky.
