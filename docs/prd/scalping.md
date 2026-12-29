# Scalping terminal

The page at `/scalping` for fast manual trading in index options, stocks,
futures, commodities and currency. One key or one click sends a market order.
Every position can carry a stop, a target and a trailing stop that OpenAlgo
itself watches, so protection goes on when the page is closed. It is for the
trader who takes many short trades and needs exits that never go out twice.

## Scope

In scope, in the desktop app and the server build alike:

- choosing an instrument, sending entries, closing and cancelling
- predefined and per-position stops, targets and trailing stops
- the monitor that watches those stops and sends the exits
- what happens to protection across restarts, broker sign-out, unclear
  answers from a broker and a switch between Live and analyzer mode

Out of scope: orders from other pages ([orders.md](orders.md)), the wider
unconfirmed-order rules for the REST API ([orders.md](orders.md)), stops of
strategies ([strategy-module-rms.md](strategy-module-rms.md)), and the feed
that brings the prices ([market-data.md](market-data.md)).

## Requirements

### Keys, buttons and entries

- **FR-SCL-01** One-Click is off until the trader turns it on, and the page remembers the choice; while it is off, no arrow key or order button sends an entry. (`src/pages/Scalping.tsx`)
- **FR-SCL-02** In the Options segment, Up buys the call, Down sells the call, Right buys the put and Left sells the put; in Equity and Futures, Up and Right buy, Down and Left sell. An arrow is an order only when it is pressed alone and nothing else uses it: not with Alt, Ctrl, Cmd or Shift, not while a list, menu or dialog is open, and not on a tab or a scrolling table. (`src/pages/Scalping.tsx`)
- **FR-SCL-03** A held key sends one order, arrow keys typed into a field send none, and entries less than 120 ms apart count as one. (`src/pages/Scalping.tsx`)
- **FR-SCL-04** F6 closes the scalping positions and F7 cancels open orders whether One-Click is on or off, also while the trader types in a field. (`src/pages/Scalping.tsx`)
- **FR-SCL-05** Every entry is a MARKET order of whole lots, at most 20 lots a click on NFO, BFO, MCX and CDS, with product MIS or NRML there and MIS or CNC on NSE and BSE. (`src-tauri/src/scalping/service/orders.rs`)
- **FR-SCL-06** The Call and Put lists reach 50 strikes either side of ATM, and building them costs one quote for the underlying, not one per strike. (`src-tauri/src/scalping/service/mod.rs`)
- **FR-SCL-07** An entry from the terminal is the trader's own action: it goes straight to the broker or the sandbox and never waits in Action Center. (`src-tauri/src/scalping/service/orders.rs`)
- **FR-SCL-08** An entry is listed under the side it was sent to, Live or sandbox, also when analyzer mode is switched while the order is on its way. (`src-tauri/src/scalping/service/orders.rs`)

### Positions, closing and prices on the page

- **FR-SCL-09** The page lists, and Close All closes, only positions opened from the terminal; every other position in the account stays as it is. (`src-tauri/src/scalping/store.rs`)
- **FR-SCL-10** A close larger than the freeze limit goes out as several orders, each a whole number of lots within the limit. (`src-tauri/src/services/batch_order_service.rs`)
- **FR-SCL-11** Closing part of a position is refused unless the quantity is a whole number of lots. (`src-tauri/src/scalping/service/orders.rs`)
- **FR-SCL-12** The quantity shown is the broker's position book's, so a leg that was closed reads flat even when the day's trades do not balance. (`src/lib/scalpingRows.ts`)
- **FR-SCL-13** The page shows a live price while it is less than 5 seconds old, and a polled quote after that. (`src/lib/scalpingTick.ts`)
- **FR-SCL-39** An order, a Close, Close All, Cancel All and the save or removal of a stop act only in the mode the page showed; when OpenAlgo is in the other mode nothing is sent or saved, the page says so and shows that mode, and One-Click goes off. (`src-tauri/src/scalping/service/mode.rs`)
- **FR-SCL-40** A second press of a row's Close before the first one is answered sends nothing, and other rows, the same contract in the other mode and F6 are not held up. (`src/hooks/useUnderWay.ts`)
- **FR-SCL-41** A price, an average or a P&L that is not known shows as `--` and never as 0; while the day's trades have not been read that holds for the booked P&L, the P&L, the MTM and what was bought and sold, and a position keeps its row and its Close. (`src/lib/scalpingRows.ts`)
- **FR-SCL-43** The positions, orders, trades and stops on the page are only ever those of the mode it shows, and after a mode change, or when the page opens, a position can be closed from its row only once the positions have been read again; positions that have not been read are said to be not known, never none, and are asked for again, at most every 5 seconds, until they are read, and then the orders and the trades are read again too. (`src/lib/trading/bookMode.ts`)

### Setting a stop, a target and a trail

- **FR-SCL-14** A predefined stop and target, in points or percent, go to OpenAlgo with the order, measured from a live price less than 5 seconds old or else from a quote read at that moment, and OpenAlgo sets them, also with the page closed and after a restart. (`src-tauri/src/scalping/monitor/predefined.rs`)
- **FR-SCL-15** When neither price can be had, the entry stands, the trader is told that its stop is not set, and it is set as soon as there is a price. (`src-tauri/src/scalping/monitor/predefined.rs`)
- **FR-SCL-44** A predefined stop is set only for a side that is proven to be held: at once from a flat position, else when the order book or the position book shows it; an order that only takes from a position sets nothing and removes nothing, and without proof after 10 seconds the trader is told once. (`src-tauri/src/scalping/monitor/predefined.rs`)
- **FR-SCL-72** A predefined level that is no price above 0 is not saved, and the trader is told which one, why and what is set instead: on a short the target, whose stop-loss is set all the same; on a long the stop-loss, and with it the target beside it. An order that adds to a position leaves the level there that it does not bring, or that cannot be set; one from flat or from the other side writes the whole row new. (`src-tauri/src/scalping/monitor/predefined.rs`)
- **FR-SCL-73** A stop or target set for a position that has turned round since is removed before an order that may turn it back goes out, wherever the price is, and the trader is told; it stays when neither the position book nor OpenAlgo's own orders show the position on the other side. A position book that shows only a part for certain (`AtLeast`) is proof on the other side, and keeps the stop on its own. While the book still shows the side before the orders that closed the new position, and the price is beyond the stop, the order is not sent. When it cannot be removed, an order that would open a position on its side is not sent. (`src-tauri/src/scalping/monitor/leftover.rs`)
- **FR-SCL-74** A target can be saved without a stop-loss on any position, also on one with nothing set or with a row for the other side; the dialog says so before a save that takes a stop-loss away. (`src/components/scalping/SetSLDialog.tsx`)
- **FR-SCL-16** An entry is not sent while a predefined stop or target is switched on without a usable value. (`src/lib/scalpingPredefinedStop.ts`)
- **FR-SCL-17** A stop is shown only after OpenAlgo has saved it, and a save or a removal that fails says so and leaves the dialog open. (`src/hooks/useTrailingSL.ts`)
- **FR-SCL-18** Stops are kept for NFO, BFO, MCX and CDS positions; one for a stock on NSE or BSE is refused. (`src-tauri/src/scalping/service/mod.rs`)
- **FR-SCL-42** Changing only the target leaves a stop that has trailed where it is, and before a save that puts it back to the price it was set at the dialog says so with both prices. (`src/components/scalping/SetSLDialog.tsx`)
- **FR-SCL-45** A stop that gets no prices, that is not known yet to get them, that waits for an order sent earlier, or that was set for the other side of the position, says so on the position's row, with what to do. (`src/components/scalping/StopNote.tsx`)
- **FR-SCL-49** A stop for a position the trader's last order has just closed or turned is not saved, and the message says what is held now. (`src-tauri/src/scalping/monitor/exits.rs`)

### Watching the stop

- **FR-SCL-19** A stop or target acts on the first price that touches or crosses it, and the stop wins when a price would meet both. (`src-tauri/src/risk/position.rs`)
- **FR-SCL-20** A trailing stop starts at 1 point of profit, follows the best price at the chosen step and never moves against the trader. (`src-tauri/src/risk/position.rs`)
- **FR-SCL-21** Stops are watched by OpenAlgo, not by the page, for Live and sandbox positions at the same time, for as long as a broker is connected; the saved stops are taken up again at the next connection. (`src-tauri/src/scalping/monitor/mod.rs`)
- **FR-SCL-22** One breach sends one exit, however many prices arrive at once. (`src-tauri/src/scalping/monitor/mod.rs`)
- **FR-SCL-23** An exit goes to the side its position was opened in: a Live position exits at the broker also in analyzer mode, and a sandbox position exits in the sandbox. (`src-tauri/src/scalping/monitor/exits.rs`)
- **FR-SCL-24** A Live stop exits only through the broker account it was set on; in another account nothing is read or sent and the stop stays. (`src-tauri/src/scalping/monitor/exits.rs`)

### Protection until the position is flat

- **FR-SCL-25** A stop is cleared only when every exit order has ended and the position book shows the position flat, never because the broker accepted an exit. (`src-tauri/src/scalping/monitor/reconcile.rs`)
- **FR-SCL-26** An exit that is refused, rejected or partly filled is tried again after 3 seconds, and ever later while it is refused, for only the part that is neither filled nor still working. (`src-tauri/src/scalping/monitor/exits.rs`)
- **FR-SCL-27** A position missing from the position book is not taken as flat, and one that reads zero with no exit filled keeps its stop for 30 seconds before it is cleared. (`src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-28** An exit order, and an order of the page, is saved before it is sent, and one that cannot be saved is not sent. (`src-tauri/src/scalping/monitor/sending.rs`)
- **FR-SCL-46** A stop and a Close never sell what an order of the Sell key is already selling: that order counts from the moment the broker accepted it, whatever the position book shows. (`src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-47** An order of the page goes out without asking the broker for anything first when the position book was read in the last 30 seconds and since the last order of its contract ended; a read that may be behind that order, or that has not ended, is never used. (`src-tauri/src/scalping/monitor/reads.rs`)
- **FR-SCL-48** While the order book cannot be read, an accepted order that may close a position holds it until the position book has shown for 30 seconds what became of it, and the trader is told which order it is. When the trader is in again meanwhile, that takes the order's own trades in the trade book, by what each of them traded and not by the order's quantity beside it, or a position that the orders of one side alone explain. (`src-tauri/src/scalping/monitor/blind.rs`)
- **FR-SCL-50** A Close and Close All never report a position as closed while an order has added to it that the position book does not show yet, or while they sent less than the book shows and no known order explains the difference. An order that may still fill explains it only as far as the book cannot show that fill already. They say what was not closed. A Close of a row is for the quantity the row shows: it says what the row shows, an order has added and the book does not show yet, and is done when the row shows no more than the book and all of that was sent. (`src-tauri/src/scalping/monitor/closing.rs`)
- **FR-SCL-70** Every close of a whole position asks the scalping stop first, in Live and in Sandbox: Close and Close All on the Positions page and in Charts, `closeposition`, Telegram, WhatsApp, a Flow and the Agent. A position whose exit is on its way is not sold again, whichever came first. Beside a stop, Close All goes by what the account holds, a position carried over at Samco included; it is no success while a part may still be open, an order of the page has filled that the position book does not show yet, or the broker did not return the positions of an exchange, and it says so; when an exit of such a position is on its way too, it says what that exit leaves. It closes one position after the other and goes by what the broker's position book shows when it comes to each: one that the book shows as closed by then is not sold again. One that cannot be read, or whose exchange the broker leaves out, is asked for once more after a second; then nothing is sent for it and it is named. (`src-tauri/src/services/order_service/close_all.rs`, `src-tauri/src/services/order_service/smart.rs`)
- **FR-SCL-71** A stop, a Close, F6 or a Sell that closes all of a position ends what every strategy holds of it, once, also when the order was found in the order book only later; a part that is refused keeps its share, and an order for less is a trade of the terminal's own, as is an exit after which a part of the position may still be open. (`src-tauri/src/scalping/monitor/shares.rs`)
- **FR-SCL-29** After a restart, an exit that was on its way is looked up in the order book and never sent a second time. (`src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-30** Exit orders from before the last 03:00 IST are treated as ended when OpenAlgo starts, and the stop protects the position again. (`src-tauri/src/scalping/monitor/mod.rs`)
- **FR-SCL-31** A stop that is changed or removed while its exit is being prepared is obeyed as it stands now: the old decision sends nothing. (`src-tauri/src/scalping/monitor/exits.rs`)
- **FR-SCL-32** An exit that would need more than 100 orders is refused with an alert, and the stop stays. (`src-tauri/src/scalping/monitor/exits.rs`)

### When something is unclear

- **FR-SCL-33** An entry or exit whose answer was lost is not sent again, also after a restart: until the order book settles it, the next order of the Buy and Sell keys for that contract is refused. (`src-tauri/src/scalping/unconfirmed.rs`)
- **FR-SCL-53** Beside an order without an answer that may have closed a part of the position, the stop protects the rest and a Close sends the rest, never more. Once the position book already shows the position without that part, nothing is sent for the rest either until the order is settled: the book cannot say whether that order or another sale made it smaller. When nothing is left to send, the refusal names the order and the way out: the Health page, and the broker's app. (`src-tauri/src/scalping/monitor/closing.rs`, `src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-51** An order whose answer was lost is never taken for an earlier one of the same contract, side and size: not for one OpenAlgo has followed that day, and not for one the order book showed before it was sent. (`src-tauri/src/scalping/monitor/reconcile.rs`)
- **FR-SCL-52** An order of the page without an answer that may have closed the position is told to the trader after 10 seconds, and at once when the price reaches the stop. (`src-tauri/src/scalping/monitor/telling.rs`)
- **FR-SCL-54** Any order without an answer that may have closed a position is told again after 5 and 15 minutes, with whether the position still shows open, and once when it no longer does. (`src-tauri/src/scalping/monitor/unfinished.rs`)
- **FR-SCL-55** What the stop sends and what the trader is told come from one rule: a stop that is hit sends its exit, or the trader is told which order it waits for. That holds too when what was held before the first order is not known. (`src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-56** The row of a position says that its stop's exit is being tried again, or needs the trader, with the reason, for as long as that lasts and on a page opened later too. (`src-tauri/src/scalping/monitor/unfinished.rs`)
- **FR-SCL-57** A stop changed or removed while all of its exit was on its way says that it had fired already, and how much was sent. (`src-tauri/src/scalping/monitor/unfinished.rs`)
- **FR-SCL-58** A message about an order that may still close the position says how much the stop, or a Close, still sends for the rest, or that nothing more is sent. When something else has been left for 10 seconds, more or less, the trader is told what it is now, for as long as such an order is open. (`src-tauri/src/scalping/monitor/rest.rs`)
- **FR-SCL-59** What is told of an order that OpenAlgo cannot follow (two in the order book that it could be, one the book does not show, one behind a refused cancel) says what the stop or a Close sends beside it: all of the position beside an order that adds to it, the rest beside one that takes a part, nothing beside one that may take all. Only then is the trader asked to manage the position themselves. The Health page says it as it is when it is looked at. (`src-tauri/src/scalping/monitor/held_orders.rs`)
- **FR-SCL-60** A message that sends the trader to the broker's app to close a position says to remove its stop or its target in OpenAlgo first. (`src-tauri/src/scalping/unconfirmed.rs`, `src-tauri/src/scalping/monitor/blind.rs`)
- **FR-SCL-61** What is told of a position beside an order without an answer is what the position book shows: "no open position" only when it shows none; on the other side than before, how much is held there, that no stop protects it or that what is set was for the other side, and what a Close sends. When nobody knows what is held, the trader is told that, and nothing is promised about a Close. (`src-tauri/src/scalping/monitor/rest.rs`)
- **FR-SCL-62** A stop is said to protect a position only while one is set that a price can reach and it can send an exit. A position with a target alone is told as that: no stop-loss is set, and the target closes the position, or what is left of it, when it is reached. Each message, the row, the Health page and the reminders name the one that is set, or that was reached. A row on which neither is set counts as a position without a stop, and says so. Without prices, without a session of its account, or with a position book that cannot be read, the message, the Health page and the row say why it sends nothing and that the trader has to watch the position; when that begins or ends while such an order is open, they are told within about 10 seconds. The row shows Not watched, or Not known, beside Needs you. (`src-tauri/src/scalping/monitor/idle.rs`, `src-tauri/src/scalping/monitor/guard.rs`, `src/lib/scalpingRows.ts`, `src/components/scalping/StopNote.tsx`)
- **FR-SCL-63** On the F&O, commodity and currency exchanges, NRML and CNC are one carried position, whichever of the two the broker shows: its stop, Close and F6 find it, and an MIS position in the same contract is never taken for it. (`src-tauri/src/brokers/common/mapping.rs`, `src-tauri/src/scalping/monitor/attempt.rs`)
- **FR-SCL-64** Where the broker has one product for F&O (Motilal Oswal), a Live order with another product is refused before anything is sent, the page offers NRML only, and a stop that is saved on MIS is removed and the trader is told. A Close, Close All, a strategy's order without an answer and the Stop of an OpenScript run that name MIS find the NRML position. (`src-tauri/src/scalping/monitor/one_product.rs`, `src-tauri/src/brokers/motilal/mapping.rs`)
- **FR-SCL-34** A Live order the broker's book never shows is held on the Health page until the trader marks it not placed; time alone never releases it. (`src-tauri/src/scalping/unconfirmed.rs`)
- **FR-SCL-35** When the saved stops cannot be read, the page keeps the last ones of the mode it is in and says they may be out of date, and the monitor goes on enforcing those it holds. (`src/components/scalping/StopsUnavailable.tsx`)
- **FR-SCL-36** Each protection problem is told to the trader once, not on every price. (`src-tauri/src/scalping/monitor/mod.rs`)
- **FR-SCL-37** Switching to another broker is refused while Live positions have a scalping stop or target, and the message says how many. (`src-tauri/src/services/broker_switch.rs`)
- **FR-SCL-38** Closing OpenAlgo while Live positions have a scalping stop or target warns first that these are not checked until it opens again. (`src-tauri/src/services/update/warning.rs`)

## Limits and defaults

| Item | Value | Read from |
| --- | --- | --- |
| Strikes offered either side of ATM | 50 | `src/pages/Scalping.tsx` |
| Most lots in one click | 20 | `src-tauri/src/scalping/monitor/mod.rs` |
| Most quantity in one order | 1,00,000 | `src-tauri/src/scalping/service/mod.rs` |
| Two entries counted as one | under 120 ms apart | `src/pages/Scalping.tsx` |
| Live price counted as fresh | under 5 seconds old | `src/pages/Scalping.tsx` |
| Chart timeframes | 1m, 5m, 15m; charts are off by default | `src/pages/Scalping.tsx` |
| Default segment, quantity and product | Options, 1 lot, NRML | `src/pages/Scalping.tsx` |
| Trailing starts at | 1 point of profit | `src-tauri/src/risk/models.rs` |
| A trailing stop is saved | at most every 1.5 seconds | `src-tauri/src/scalping/monitor/mod.rs` |
| A trailing stop is shown on the page | at most every second | `src-tauri/src/scalping/monitor/mod.rs` |
| Wait before a refused exit is tried again | 3, 6, 12, then 15 seconds | `src-tauri/src/scalping/monitor/retries.rs` |
| An order without an answer is told again after | 5 and 15 minutes | `src-tauri/src/scalping/monitor/unfinished.rs` |
| Position book read again when the leg is missing | 2 more times, 300 ms apart | `src-tauri/src/scalping/monitor/attempt.rs` |
| Unexplained zero before a stop is cleared | 30 seconds | `src-tauri/src/scalping/monitor/mod.rs` |
| Most orders in one exit | 100 | `src-tauri/src/services/batch_order_service.rs` |
| Saved stops that cannot be read | tried again after 0.5 s, at most 30 s apart; told after 3 failures | `src-tauri/src/scalping/monitor/consumer.rs` |

## Different from OpenAlgo web

- An arrow key that moves a list, a tab or a table is not an order, nor is one
  pressed with Alt, Ctrl, Cmd or Shift. On the web choosing a strike with the
  arrow keys can also send a market order.
- A stop is cleared when the position is flat. The web clears it when the
  broker has accepted every order of the exit, so an order that is rejected
  after that leaves the position without protection.
- A Close pressed while a stop's exit is on its way is refused. The web sends
  the part the exit has not sent yet.
- An order without a clear answer is never sent again before it is settled, by
  the order book or by the trader on the Health page. On the web a Close pressed
  3 seconds after the trader heard of it repeats it, a stop beside an unclear
  Close goes by the position book after 30 seconds, and a stop whose own exit is
  unclear waits for the trader to set it going again.
- Stops of Live and sandbox positions are watched together. The web watches
  the mode that is on, so switching to analyzer mode leaves Live stops unseen.
- An order that cannot be saved is not sent. The web sends a stop's exit all the
  same, so a restart just then does not know of it.
- Predefined stops are measured from a fresh price, and a missing price is
  said aloud. The web uses whatever tick it holds, or skips the stop silently.
- OpenAlgo sets a predefined stop once the position is proven to be there. The
  web's page sets it after every accepted order, so a sell that takes half off a
  long replaces the long's stop with one for a short.
- A stop shows after it is saved. The web shows it first, and takes it back when
  it could not be saved.
- Saved stops that cannot be read show as out of date for as long as that lasts.
  The web says it once, and a page just opened then shows no stops.

## Related

- Feature file: [scalping.feature](../bdd/scalping.feature)
- Reference: [scalping.md](../scalping.md)
- Related requirements: [orders.md](orders.md), [sandbox.md](sandbox.md),
  [market-data.md](market-data.md), [brokers.md](brokers.md)
