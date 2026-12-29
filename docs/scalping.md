# Scalping terminal

A keyboard-driven terminal for fast intraday trades in options, futures and
equity, with stop-loss, target and trailing protection that OpenAlgo watches
for you. It is the web's Scalping Terminal, carried over; the protection
rules are stricter in the desktop, as described below.

Open it from the side menu: **Terminals**, **Scalping** (`/scalping`).

- [Choosing what to trade](#choosing-what-to-trade)
- [Placing orders](#placing-orders)
- [Stops, targets and trailing](#stops-targets-and-trailing)
- [What watches your stops](#what-watches-your-stops)
- [When a stop or target is hit](#when-a-stop-or-target-is-hit)
- [The protection rules](#the-protection-rules)
- [When the stop list cannot be read](#when-the-stop-list-cannot-be-read)
- [Books, Close All and Cancel All](#books-close-all-and-cancel-all)
- [Sandbox and Live](#sandbox-and-live)
- [Switching brokers, quitting and the next day](#switching-brokers-quitting-and-the-next-day)
- [Differences from OpenAlgo web](#differences-from-openalgo-web)
- [Developer reference](#developer-reference)

## Choosing what to trade

- **Exchange**: NSE, BSE, NFO, BFO, MCX or CDS.
- **Segment**: Equity (NSE and BSE), Options or Futures (the derivatives
  exchanges).
- **Options**: pick the **Underlying** (indices first, then stocks; type to
  filter), the **Expiry** (the nearest is chosen for you) and the **Call
  Strike** and **Put Strike** (at the money by default, with up to 50 strikes
  either side; for MCX and CDS from the current-month future's price).
- **Futures**: the nearest expiry is chosen for you. **Equity**: search the
  symbol.

Ticker cards show the call, the underlying and the put (or the one
instrument) with their last price and the day's range, live from your
broker's feed. **Charts** adds small charts (1m, 5m or 15m); they are off by
default. The header shows the last order's round trip in milliseconds and the
state of the feed (Live, Polling (REST), Connecting or Disconnected), with a
banner explaining it when the feed drops.

## Placing orders

Every entry is a **MARKET** order.

| Key | Options | Futures and equity |
| --- | --- | --- |
| Up arrow | Buy Call | Buy |
| Down arrow | Sell Call | Sell |
| Right arrow | Buy Put | Buy |
| Left arrow | Sell Put | Sell |
| F6 | Close All Positions | Close All Positions |
| F7 | Cancel All Orders | Cancel All Orders |

- **One-Click** must be on for the arrow keys and the order buttons to place
  orders; it is remembered across reloads. An arrow key is an order only when
  you press it alone and nothing else uses it: not while you type in a field,
  while a list or a dialog is open, on a tab or a scrolling table, or together
  with Alt, Ctrl, Cmd or Shift. A held key does not repeat orders.
- **F6 and F7 always work**, even while you type and with One-Click off. On a
  Mac the function keys may control the screen or the sound instead; press Fn
  with them, or use the on-screen buttons, which always work.
- **Quantity** is in lots for derivatives (the card shows the lot size), up
  to 20 lots per click, and in shares for equity. **Product** is MIS, NRML or
  CNC as the segment allows. In Live at Motilal Oswal, F&O has NRML only: the
  broker has one product for it, which is carried to the next day, so an MIS
  order is not sent.
- Orders placed here are your own actions in the app: they follow the
  analyzer switch (sandbox or your broker) and are never queued in the Action
  Center, whatever the order mode.

## Stops, targets and trailing

Two ways to protect a position:

- **Predefined SL and Target** in the order card: tick **SL** and/or
  **Target** and set a value in points (**Pts**) or percent. Every order that
  opens a position, adds to one or turns one round gets them. An order that
  only takes something off a position, or that is refused, leaves the stop there
  as it is. With only **Target** ticked, an order that adds to a position sets
  the target and leaves the position's own stop. With only **SL** ticked, it sets
  the stop and leaves the position's own target. An order with one of the two
  ticked that opens a position or turns one round leaves nothing of what was set
  before. With neither ticked, a stop or target that is still on the row of a
  closed position stays while the price has not reached it, and counts for the
  new position: look at the row first. See
  [When a predefined stop is set](#when-a-predefined-stop-is-set).
- **Per position**: **Set SL** (or **Set Call SL** and **Set Put SL**) in the
  order card, or **Risk** on a row of the Positions tab, opens "SL, Target,
  Trailing" for that position: **Stop-loss price**, **Enable trailing
  stop-loss** with a **Trailing step**, and an optional **Target price**.
  The dialog checks the direction (a long position's stop must be below the
  price, a short one's above). **Clear SL** removes it. The dialog shows the
  price the stop was set at. When you change only the target, a stop that has
  trailed stays where it is. Another trailing step, or turning trailing off,
  puts it back to the price it was set at; the dialog says so before you save,
  with both prices. To keep the stop where it is, enter that price as the
  stop-loss price. A target can be saved without a stop-loss: leave the
  stop-loss field empty and trailing off. A position with only a target shows an
  empty stop-loss field. When you empty the field of a stop that is set, the dialog
  says before you save that this removes the stop-loss.

Trailing moves the stop only in your favour (up for a long, down for a
short) and starts only once the position is at least one point in profit.
The Positions tab shows each row's SL, TP and TSL.

**A target alone does not protect a position.** It closes the position when the
price goes your way, and nothing closes it when the price goes the other way,
however far. So where OpenAlgo says of a stop that it protects the position, it
says of a position with only a target: "Only a target is set for this position, no
stop-loss. The target still closes the position when it is reached." With both set,
the stop protects the position, and you are told which of the two was reached.

Stops are kept for positions on NFO, BFO, MCX and CDS, as on the web.

A row says so when its stop or its target cannot act, and names the one that is
set:

- **Not watched**: no prices reach OpenAlgo for the contract, so the stop and
  the target cannot act. Watch the position yourself until the note goes away.
- **Not known**: OpenAlgo has not said yet whether prices reach the stop, as for
  a moment after it was set. Watch the position yourself until the note goes
  away.
- **On hold**: an order sent earlier may still close the position, so the stop and
  the target send nothing beside it. The row names that order. Check it, and watch
  the position yourself until the note goes away.
- **Needs you**: an order that may have closed the position, or a part of it, has not
  been confirmed (see [How you are told](#how-you-are-told)). When no prices come
  either, **Not watched** or **Not known** stands beside it: then the stop sends
  nothing for the rest of the position.
- **Wrong side**: the stop was set for a position the other way round. Press
  **Edit** and set it again.
- **Nothing set**: neither a stop-loss nor a target is on the row, so OpenAlgo does
  not close the position by its price. Press **Set** to set one.

### When a predefined stop is set

The levels go to OpenAlgo with your order, and OpenAlgo sets the stop, not the
page. So it is set also when you leave the page or close the browser right after
the order, and after a restart. It is measured from the price on the page as you
pressed the key or, when that is older than 5 seconds, from the price OpenAlgo
asks for.

- **You held nothing:** the stop is there as soon as the order is accepted. If
  the exchange rejects the order afterwards, the stop goes again.
- **You held something, or another order of yours is still open:** the stop there
  stays until it is certain what your order did. The new one is set when the
  order book shows the order filled and that leaves you on its side, or when
  the position book shows it.
- **You change the stop yourself meanwhile:** yours stays, unless your order turns
  the position round and yours is for the side you no longer hold. Once OpenAlgo
  knows that the order has closed or turned the position, a stop for the old side is
  refused, because the row you set it on is out of date. The message says what you
  hold now.

A stop is never set for a side nobody can be sure of. When 10 seconds do not show
what became of the order, or there is no price, you are told once, with the
contract and what to check, on every page and on your alert channels. OpenAlgo
goes on looking and sets the stop when it knows; then you are told that too.

**A level that is no price is not set, and you are told.** On a Sell the target is
below the price, so one of 10 points on an option you sell at 8, or of 100% and
more, is not above 0. A stop-loss ticked beside it is set all the same, and a
target that is on the position already stays: "its predefined target is not set,
because a target 10 points below the price of 8.00 is not above 0. Its stop-loss is
set at 13.00." On a Buy the same goes for the stop-loss; then the target beside it is
not set either, as a target alone does not protect the position. The order itself
stands in both cases.

A price, an average or a P&L that is not known shows as `--`, never as 0, and
so does the MTM while one of its rows has no P&L. The day's trades are read
apart from the positions: until they are read a position has its row and its
Close, and its R. P&L, its P&L, its buy and sell columns and the MTM show `--`.
Without an average price the dialog shows its **Entry** as `--` and measures
from the last price, the one the position's row shows; with neither, it waits
for a price.

## What watches your stops

OpenAlgo itself, not the page. Stops are saved in OpenAlgo's database, and a
monitor inside the app checks every price for every protected position:

- It keeps working when you leave the scalping page or close a browser tab
  showing it.
- It reads prices from your broker's live feed; each tick drives one check of
  the stops on that symbol. While no prices come, stops are not checked. A
  dropped connection is opened again by itself. When the broker refuses the
  login or ends the feed, it stays down until you sign in to your broker
  again. **Run checks** on the Diagnostics page shows its state
  ([Health monitoring](health-monitoring.md#run-checks-diagnostics)).
- It runs while a broker session is signed in: it starts when you sign in to
  your broker (or the session resumes) and stops when the session ends. At a
  sign-in the prices are asked for as soon as your broker's instrument list
  is loaded; the first sign-in of the day downloads it first.
- A contract your broker's feed does not take (it can be full) is asked for
  again after 5, 10 and 30 seconds and then every minute, so its stop is
  watched as soon as there is room.
- **You are told when a stop is not watched**: "Scalping stop or target
  not watched: ..." appears once on the Health page, with the reason and what to
  do, about 30 seconds after a contract could not be subscribed, a minute
  after the feed went down, and at once when the broker refused or ended the
  feed. It goes away by itself once the prices are back. The page does not
  wait that long: it shows a stop as watched only once the feed has taken its
  contract, and as not watched as soon as the price connection is down.
- Trailing changes are pushed to the page and saved, at most every 1.5
  seconds; a move within that time is saved at the end of it, and at once
  when you sign out or quit. A stop you change meanwhile is never
  overwritten by an older trailing level.

It does not run while OpenAlgo is closed or the computer sleeps: see
[Switching brokers, quitting and the next day](#switching-brokers-quitting-and-the-next-day).

## When a stop or target is hit

1. The monitor claims the exit under the same lock that checked the price, so
   one breach sends one exit, however many ticks arrive.
2. It reads the position book for what is held now and sends a MARKET exit
   for that quantity, in whole lots and split into orders no larger than the
   exchange's freeze quantity.
3. A Live position's exit goes to your broker directly, marked as already
   decided (`force_live`), so it never waits in the Action Center and is never
   sent to the sandbox because analyzer mode was turned on meanwhile. A
   sandbox position's exit goes to the sandbox.
4. The stop is cleared only when the position is flat (see the rules below).

**Close and stops never sell the same position twice.** A stop that is hit while
your Close is on its way sends nothing, and a Close pressed while a stop's exit
or another Close is on its way is refused:

> Your Close is already under way. Nothing was sent for this one.

A stop that is hit but still waits for the position book has sent nothing yet: your
Close takes over from it. Nobody waits for that book longer than 5 seconds.

The broker's position book is often a few seconds behind an order. Until it has
caught up, OpenAlgo goes by the orders it sent itself, also after you removed the
stop, saved it again or restarted OpenAlgo. The orders of the Buy and Sell keys
count too: one that takes something off a position from the moment the broker
accepted it, one that adds to it once it is filled. So a stop does not sell what
your Sell key is selling already, and neither does a Close.

Each order is written down before it is sent. If it cannot be saved, it is not
sent, and the message says so.

As a rule a key press does not wait for your broker. What you held before an order
comes from the last read of the position book, and the page reads that book again every 20
seconds and after every order. Only when nobody has read it in the last 30 seconds,
or not since your last order in that contract ended, is it read before the order
goes out, for at most half a second. A trade you make in your broker's own app is
known here after the next read.

One key press can wait longer: an order for a contract that still has an earlier
stop on the same side. That stop must not close the new position, so OpenAlgo first
makes sure that the price is not already beyond it. If no price has come for 10
seconds, it asks for one, which takes at most a second. If the price is beyond the
stop, it reads the position book, for at most 5 seconds, to see whether the old
position is closed. An order that takes something off the position is not held up
by this.

If the position book cannot be read, **Close** goes by the row you pressed. Not
when something of that position was sold just before, or may be being sold, and
not in the minute after a position in that contract was closed or OpenAlgo was
started: the row may be the old one, so nothing is sent and the message says so.
Refresh the positions and press Close again.

If the order book cannot be read, OpenAlgo does not see whether an order has
filled. A Close and a stop send nothing beside one that may still close the
position, except for the part that goes beyond that order, and say which order it
is. The position book settles it instead:

- The open orders count as filled once it has shown for 30 seconds just what they
  leave, and the last of them was sent at least 30 seconds ago.
- An order that was to close the position is over once the position has been gone
  for 30 seconds.
- When you were out and in again meanwhile, orders on both sides are open, and the
  position book shows the same whether both have filled or neither has. OpenAlgo
  then reads the trade book as well: an order counts as filled once its own trades
  come to all of it. A trade that names the whole order's quantity, as at Shoonya
  and the XTS brokers, counts only for what it traded itself. When the trade book
  does not say, the position book settles only one side, once it has shown for 30
  seconds what the orders of that side alone leave.
- An order whose answer was lost is not settled like this. It waits for the order
  book.

So right after a Close and a new entry, that new position can stay without a
working stop until the trade book shows both orders. When it does not, or cannot be
read either, that lasts until the order book is back. The row says **On hold** after
10 seconds, and after half a minute you get a message that names the order. If the
price reaches the stop before that, you are told then, and told again when you open
a new position behind the same order. Check the order in your broker's app:

- If it is still open there, cancel it before you close the position yourself.
- If it has ended and the position is still open, close the position there.

You are told when the stop works again.

The position book does not say whose order changed a position. Your own trade in the
broker's app, or an order of a strategy, Flow or the API in the same contract and
product, can look like the fill of the order that OpenAlgo waits for. That order is
then over for OpenAlgo while it can still fill, and the stop of your next position
could sell beside it.

At some brokers the trade book cannot settle orders on both sides, so the new
position is on hold until the order book is back:

| Broker | Why |
| --- | --- |
| 5paisa | The trade book gives the exchange's order number, not the one of the order book |
| Groww, IndMoney, Nubra, Paytm Money, Sahi | The trades are read through the list of orders, or take their order's number from it, and it cannot be read then |
| Rupeezy | Only on MCX, when a trade comes without its contract: its quantity may be in lots |
| Tradejini | Only when the order filled in two equal trades at one price in the same second: the trades have no number of their own, so they count as one |
| mStock | It is not known whether a trade's quantity is its own or the whole order's |
| Alice Blue, Definedge, Dhan, Fyers, HDFC Securities, IIFL Capital, Kotak Securities, Nuvama, Pocketful, Upstox | Only when the order filled in several trades: it is not known whether a trade's quantity is its own or all that the order had filled by then |

Three more cases last until the order book is back. The row and the message say so
in each of them:

- What the position book shows is not what your orders should have left. An order
  that filled only in part does that, and so does one that was rejected or cancelled
  when you traded on within half a minute. A position of 0 does not settle it when
  more was sent to close it than you held: one of those orders can still be open at
  your broker, and it would sell your next position.
- Your broker did not say in time what you held before the first of these orders.
  OpenAlgo cannot tell then which of them the position book shows already.
- An order has no answer.

The stop waits in these cases and tells you, because selling a position twice is
worse. When you were told before that it still protects a part, you are told when
it does not any more, and when it does again.

A stop does not stay behind when you close its position yourself on the
page (**Close**, **Close All Positions** or F6). A Close is followed in the order
book like the stop's own exit, and the stop goes once the Close has filled and the
position book agrees. Some brokers drop a closed position from the book instead
of showing it at zero: that counts as closed when your Close filled all of it,
and proves nothing otherwise. An order you place in the same contract meanwhile
keeps the stop.

A position closed elsewhere (at the broker, or by another program) is not
followed; clear its stop yourself. Your next entry in that contract protects you
from it: when the price is already beyond an old stop, it is removed before the
order goes out if the book shows the old position closed. Otherwise the order is
not sent, and the message says why: the book does not show whether the old
position is closed, the book could not be read just now, or the stop's own exit
has just filled and the book is behind it, or orders that close the old position
are still under way. An order on the other side of the stop (the Sell key while
you are long) is never held up by it.

A stop or target that is left when your order turns the position round counts for
no position any more; the row says **Wrong side**. When your next order may turn the
position back, OpenAlgo removes it before that order goes out, wherever the price is,
and says so: "it was set for a short position, and the position is now 65 long."
So the new position has only what that order brings. OpenAlgo does this when the
position book, or its own orders while the book is behind them, show the position on
the other side. When neither does, the old stop stays, as it may be right. At Samco,
where only a part of a position may be certain, that part is enough: on the other
side the stop goes, on the stop's own side it stays. When it cannot be removed, an
order that would open a position on its side is not sent, and the message says why;
one that only closes what you hold goes out.

While an entry is on its way, no stop on that contract is removed. If a stop cannot
be removed because OpenAlgo cannot write to its data folder, it stays in force and
you are told, because it would also close a new position in that contract.

## The protection rules

These are deliberate departures from the web, which clears a stop once every
order of its exit is accepted. Each comes from a way a real position could
otherwise be left with nothing watching it.

- **An accepted exit is not a flat position.** Protection stays until every
  exit order has ended and the position book shows the position flat. If an
  exit is rejected, cancelled or only partly filled, the stop is still there,
  and a retry sends only the quantity that is neither filled nor still
  working.
- **A carried F&O position is one position, whatever your broker calls it.** NRML
  and CNC are the same on the F&O, commodity and currency exchanges: Nubra shows an
  NFO position bought as NRML under CNC, and its stop, Close, F6 and the Positions
  tab find it. An MIS position in the same contract stays another one.
- **No stop on a product that your broker does not have.** Motilal Oswal carries
  every F&O order to the next day and shows it as NRML, so a stop on MIS would never
  find its position. A Live MIS order is refused there before anything is sent, and
  the page offers NRML only. A stop that an earlier version saved on MIS is removed
  when you sign in, and you are told, with its prices, to set it again if you still
  hold the position: it never worked, and it could sell something else now. Analyzer
  mode has MIS as before.
- **A position the book does not show is not flat.** A missing row is flat
  only when the position's own exits filled all of it. A row whose quantity
  cannot be read is never flat. A zero row when every exit ended unfilled is
  not trusted either: the book is read again (twice, 300 ms apart, and a zero
  row with no exits gets 30 seconds for the broker's book to catch up). If it
  still cannot be told, the stop stays, no exit is sent, and you are alerted:
  "the broker's position book does not show this position...".
- **A book that cannot be read refuses the exit.** The position stays
  managed, you are told, and it is tried again. The web does the same.
- **An exit is saved before it is sent.** If an exit order cannot be written
  to the database, it is not sent, and the remaining parts of that exit stop.
  You are told at once, with what to do; it is tried again every 3 seconds
  while the price is beyond the stop. If a stored exit cannot be read back, no
  further exit is sent for that position automatically.
- **A refused exit is tried again, ever later.** While the price stays beyond
  the stop, the pauses are 3, 6, 12 and then 15 seconds. They start
  again at 3 seconds after a fill and after you changed the stop. An exit the
  broker accepted and then rejected or cancelled counts as refused. The row says
  **Trying again** with the reason until an exit gets through, also on a page you
  open later.
- **An exit that rests is not sent twice.** Some brokers turn a market order
  into a limit order, which can stay open. If it has not filled after 10
  seconds with the price still beyond the stop, you are told its number and
  quantity. If you cancel it, the exit is tried again while the price is beyond the
  stop, for what no other order may still close.
- **An exit whose cancel or change the broker refused** may be shown as rejected
  while it works on. It is listed under Unconfirmed Orders on the Health page and
  not sent again, with how much the stop still protects beside it; a stop you save
  meanwhile says that it waits when that is nothing. It is
  over once the position book has shown for 30 seconds that nothing is left of its
  position, or when you mark it as not placed. One that was to open a position ends
  only when you mark it.
- **A part you add elsewhere while the exit is on its way waits.** OpenAlgo does
  not know of an order in your broker's own app. The stop sells that part about half
  a minute after that exit has ended, once the position book can be
  trusted. You are told that it waits.
- **A decision is acted on only for the stop it was made on.** Each stop has
  a version; the monitor checks the stop's row and version before placing an
  exit and before clearing, so a stop you edited or cleared a moment earlier
  is never acted on with old values.
- **A stop closes only the side it was set for.** If the position has turned
  (a stop left from a long position meets a short one), nothing is sent and you
  are told to remove the stop or set it again. While the position book is only
  behind the orders sent, the stop waits for it.
- **An order the broker did not confirm holds the position.** While a stop's
  exit, your Close or an order of the key that takes from the position has no
  answer, that quantity is not sent again. The stop goes on protecting the rest,
  and **Close** sends the rest, for as long as the position book still shows all
  of it: hold 130 with 65 unconfirmed, and either sells the other 65. **Once the
  position book shows only 65, nothing is sent for them either** until the order
  is settled: the order may have filled already, or the book may show another
  sale and the order may still take these 65. When nothing is left to send,
  Close says which order it waits for and what you can do. Each message says how
  much the stop still protects, or that nothing more is sent, by the same count
  that decides what is sent, and you get another one when that has been different
  for 10 seconds. The Health page says it as it is when you look. You are told after 10
  seconds, at once when the price reaches the stop, and again when it is
  settled. While it lasts, you are told again after 5 and after 15 minutes of an order
  that may have closed the position, with whether the position still shows open; when
  it no longer does, you are told that once. The row says **Needs you** all the while. Check the order book; if
  the order is not there, mark it as not placed on the Health page, which lists
  it after about half a minute. It is listed there also while the order book
  cannot be read, but you can mark it only once the book is back. OpenAlgo
  refuses that when the order book or the trade book shows the order, and when
  it cannot check the order against its other orders just then. An order that
  adds to the position holds only the next order of the Buy and Sell keys back,
  not a Close or a stop.
- **What you are told of the position is what the position book shows.** The order
  without an answer may have turned it: hold 65 long, press Sell for 130, and once the
  position book shows 65 short the message, the Health page and the reminders say so,
  that no stop protects it (or that what is set here was for the other side), and what
  a Close sends. "No open position" is said only when the book shows none. When neither
  the book nor your orders say what you hold, the message says that OpenAlgo does not
  know, and promises nothing about a Close.
- **A stop is said to protect only while it can send.** When no prices reach OpenAlgo
  for the contract, when you are not signed in to your broker or to another account, or
  when the position book, which every exit reads first, could not be read for 10
  seconds, the message says that instead, and that you have to watch the position
  yourself. When that begins or ends while such an order is open, you get another
  message after 10 seconds.
- **What a book leaves out does not say that an order was not placed.** When the
  broker does not return the orders or the trades of the order's exchange (IndMoney
  and Groww answer for each segment on its own, HDFC Sky for the orders that are open
  and those that have ended), the message on the Health page and "Not placed" say that
  the book could not be read, and you can try again. An order or a trade in the
  book that does not say its contract, or whether it bought or sold, may be yours, so it
  holds the order as well. So does one in a contract that OpenAlgo's contract list does
  not have.
  IndMoney's trades never say the side: OpenAlgo takes it from the order book, so
  this is what you read there when the trade's order is not in it. Look at that trade
  in your broker's app. If it is this order's, the order filled: manage its position
  at the broker yourself. If it is another order's, press "Not placed" again once the
  order book shows that order. Otherwise you can do it once the books no longer show
  the trade, usually the next trading day. A trade in another contract or on the other
  side does not hold the order.
- **A stop you change or remove while its exit is being sent may have fired
  already.** What was on its way goes out, and nothing after it. You are told how
  much was sent. A changed stop protects only what that exit leaves of the position.
- **Two orders in the book that could be the unconfirmed one** leave it unconfirmed
  until both have filled or you sign in to your broker on the next trading day. It
  holds back what any unconfirmed order does, and no more: a Sell of all you hold
  holds the stop and Close, one of a part holds that part, and a Buy holds neither.
  The message says which, and asks you to manage the position yourself only when
  nothing more is sent for it. Orders OpenAlgo knows are left out: those of
  the page, a Close or a stop earlier that day, and those it had read in the order
  book before the unconfirmed one was sent. OpenAlgo reads that book only while it
  follows an order, so an order you placed in your broker's app at another time can
  be one it does not know. When two orders of the position are
  unconfirmed, such as the stop's and yours, and two in the book fit them, each is
  one of them and nothing is held.
- **An exit goes only through the account the stop was set on.** A Live stop
  records the broker and account. If OpenAlgo is signed in to another broker
  or account, the exit is not sent there; the stop stays and you are alerted.
- **Each problem is reported once**, not on every price, and once more when it is
  over; an order nobody has confirmed is reported again after 5 and 15 minutes.
  Whoever closes a position in the broker's app is told to remove its stop or its
  target here first, because either would sell it again until the position book shows
  it closed.
  See [How you are told](#how-you-are-told). A stop whose prices do not
  come is reported as `scalping_not_watched`.

An order of the page, a Close or a stop's exit that the broker accepted but whose
order the book no longer shows is judged like any unconfirmed order: in Live it is
held until it is found or you mark it on the Health page
([Unconfirmed orders](health-monitoring.md#unconfirmed-orders)).

## How you are told

When a stop or a Close needs you, OpenAlgo tells you in three places:

- **On every page**, as a message that stays until you close it, also with
  alerts switched off. The next message about the same position takes its place.
- **On your alert channels** (Telegram, WhatsApp, Slack, Discord), so also with
  the browser closed: "Stop Needs You", and "Stop No Longer Needs You" when it is
  over. Every channel that is on and receives at least one group of alerts gets
  it; there is no separate switch. Just after OpenAlgo starts, WhatsApp may still
  be connecting: the message then waits for it, up to two minutes.
- **On the Health page**, one alert per position, which goes away when it is over
  ([Health monitoring](health-monitoring.md#alerts)).

The message says what happened and what to do next. For example, when the broker
refuses an exit:

> Scalping stop for NIFTY06OCT2622000CE NFO: the broker refused its exit:
> Insufficient margin. The position is still open. The exit is tried again while
> the price is beyond the stop, for what no other order may still close. If you
> close the position in your broker's app, remove the stop here first.

For a position with only a target the message begins "Scalping target for" and
speaks of the target.

The same refusal is not repeated until there was a fill, you changed the stop, or
the stop is hit again after ten quiet minutes. A page you open later does not show
an earlier message; the Health page does, and the row of the position says what is
still open:

| On the row | What it means |
| --- | --- |
| **Trying again** | The last exit did not get through, and it is tried again while the price is beyond the stop or the target, for what no other order may still close. Or it was sent again and has not filled yet |
| **Needs you** | An order that may have closed the position has not been confirmed. That part is not sent again, and the row says what is left for the stop or the target, or why it sends nothing |
| **Needs you, trying again** | Both: a part is not confirmed, and another part was refused |
| **On hold** | An order at your broker may still close all of the position, so the stop and the target send nothing |
| **Not watched**, **Not known** | No prices reach the stop or the target, or OpenAlgo cannot say yet whether they do. Shown beside **Needs you** as well |
| **Wrong side** | The stop or the target was set for the other side of the position |
| **Nothing set** | Neither a stop-loss nor a target is on the row, so nothing closes the position by its price. Shown beside **Needs you** as well |

## When the stop list cannot be read

Since #164, if OpenAlgo cannot read the saved stops (for example the database
is busy), the page does not show an empty list as if you had no stops. It
keeps the stops it showed last and says, in the order card:

> Saved stop-losses could not be read; the stops shown may be out of date.
> The ones OpenAlgo already holds go on as before.

The first time, a message also says "Failed to load active stop-losses —
verify manually". The stops the monitor holds in memory go on as before.
Wait and refresh; if it keeps happening, restart OpenAlgo. (Behind it,
`GET /scalping/api/sl` now answers an error instead of an empty list.)

## Books, Close All and Cancel All

The Positions, Order Book and Trade Book tabs show the instruments this
terminal has traded (the scalping list), since a broker position carries no
tag saying where it came from. Each position row has **Close** (a
freeze-safe exit for that row) and **Risk**.

The page reads the tabs again each time you open it and each time the mode
changes, and the positions every 20 seconds too. Until its positions are read the Positions tab says "Reading your
positions", the net quantity and the MTM show `--`, and there is no row to
close. If they cannot be read it says so, never that you hold nothing, and asks
for them again by itself, at most every 5 seconds, until they are read or you
leave the page. F6 is no way around this: it closes what the same position book
shows, so while that cannot be read F6 closes nothing. If a position cannot
wait, close it in your broker's own app. When the positions come back, the page
reads the orders and the trades again too, as those from before do not have such
a close. Until the trades are there, R. P&L and the MTM show `--`.

The Order Book and Trade Book tabs say "Reading your orders" and "Reading your
trades" in the same way, and say so when they could not be read. Open the page
again to try those once more.

**Close** is off from the press until its request is answered, so a second
press sends nothing. Then it is on again, although your broker's position book
can still show the position for some seconds. A Close that is under way in one
mode does not hold up the Close of the same contract in the other.

- **Close** sells what the position book shows now, at most the quantity of the
  row, less every order that may still close a part of it. A Close in several orders
  counts as done only when the broker accepted all of them; otherwise the message
  says how much is still open and why. After an order without an answer the next
  ones are not sent: press Close again for them. The part in doubt is never sent
  again.
- **Close All Positions** (F6) closes the positions in the scalping list and
  names each one it could not close, with the reason. With Samco that includes a
  position you carried over from an earlier day, which the Positions tab does not
  show: Samco's position book of the day leaves it out.
- **Samco has two position lists**, one of today and one of what you carried
  over. Once you trade a carried-over position again, the two can state it
  differently, and this page sends only what is held for certain.
  - Both lists have it on the same side, in two sizes: a stop, Close, Close All
    and F6 send the smaller size. More of the position may still be open. All of
    them say so and none of them says that the position is closed; a stop says
    it once. Look in Samco's app and close there what is still open. If the
    position has a stop here, remove the stop here first. No stop or Close sends
    more for the position until half a minute after that exit has filled, unless
    you add to it. After that the stop, or a Close you press, sends what is
    certain then.
  - They are on opposite sides, or one has nothing left of what you carried
    over: the size is not known. A stop, Close, Close All and F6 then send
    nothing for it, for as long as the lists differ, which can be all day. Close
    All and F6 name the position, and the stop tells you once its price is
    reached. Close such a position in Samco's app.
  - Both lists show 0 for a position you carried over, sold and bought again: it
    can still be open, so it is treated in the same way. One you only sold is
    closed. If neither list shows it at all, F6 cannot name it, so look in
    Samco's app.
  - Both lists have the same size: it is taken as the size of the position.

  Stop of an OpenScript strategy goes by the two lists too. Where the size is
  not known, or the strategy holds more than the smaller size, it sends nothing
  and the strategy keeps running. While you have a stop on any position, Close All
  on the Positions page and `closeposition` from an API client go by both lists
  for every position, as F6 does, and say what may still be open. Without a stop
  they go by Samco's list of today wherever it has the position, and so does
  Close there on a contract without a scalping stop. The Strategy page's Stop
  goes by what the strategy itself bought and sold. So look at a position you
  carried over in Samco's app before you use one of these.
- **In the first seconds after an order** the position book may show it before
  OpenAlgo has seen in the order book that it filled. Close and F6 leave out what
  a Sell may still sell (or a Buy, for a short position), so that nothing is sold
  twice. If the position book shows that Sell already, this part stays open. They
  then say how much may still be open and which order it is about, and are no
  success. Press Close again in a few seconds for that part, or in half a minute
  while the order book cannot be read.
- **Within half a minute of a Sell** (or a Buy, for a short position) OpenAlgo
  may not know whether the position book shows that order already: the book did not
  answer in time before the order, or Samco's lists had two sizes. Close and F6
  then count the order off once more, so that nothing is sold twice. They say how
  much more may still be open, and are no success. Press Close again half a minute
  later for that part.
- **Right after an entry** the position book may not show it yet. Close and F6 then
  say so, and how much was not closed, instead of reporting that all is closed.
  Press again in a few seconds. If the book did not answer in time before the
  entry and shows no position after it, they say that it may not show your last
  order yet: press again in half a minute. **Close** goes by its row: it says this
  of what the row shows and the position book does not. If the row does not show
  the entry yet either, Close is done with what the row shows, and the rest
  appears in the row once the position book has it.
- **Cancel All Orders** (F7) cancels every open order, not only the
  scalping list's, as the API's cancel-all does.

**Close** and **Close All** on the Positions page and in Charts, `closeposition`
from an API client, Telegram and WhatsApp, a Flow and the AI Agent check with the
stop first, as Close does here: a position whose exit is on its way is not sold
again, and Close All names it. An order with a quantity of its own does not,
such as one from a chart, a strategy's own exit, or a client's order: right after
a stop was hit or a Close was pressed, wait for the position to go before you
send one, or it can be sold twice. OpenAlgo web has this limit for Close All too
([order outcomes](port/order-outcomes.md#one-sender-per-scalping-position)).

**Close All on the Positions page beside a stop.** In Live, while you have a stop
on any position, or an order of this page is still followed (it is open, has had
no answer, or ended less than a minute ago), Close All closes one position after
the other, each with a MARKET order of its own:

- It reads each position again when its turn comes, and sells what your broker
  shows then. One that the position book shows as closed by then is not sold a
  second time. If your broker does not answer, refuses the read because it came
  too soon, or leaves the exchange out, OpenAlgo asks once more after a second.
  Then nothing is sent for that position, the message names it, and Close All goes
  on with the next one.
- **It goes by what the position book shows at that moment, and the book can be
  some seconds behind.** A position without a stop that you, a strategy or
  another app has just closed can still be in it, and is then sold again. Wait
  until it has gone from the list before you press Close All, and do not press
  Close All twice in a row. For a position with a stop OpenAlgo counts its own
  exits, so it does not sell those again.
- It says when an order of this page has just filled and the position book does
  not show the position yet, and names the exchanges whose positions your broker
  did not return. If an exit of that position is on its way too, it says so, and
  how much of the position the exit leaves.
- With Fyers this replaces the broker's single request to exit all positions.
- An order above the exchange's freeze quantity is not split, except for a
  position with a stop. If your broker refuses it, the message names the
  position: close it in parts.

Without a stop and without such an order, the broker's own way of closing all
positions is used, as before.

**What your strategies hold ends with the position.** When a stop, a Close, F6 or
a Sell of all of it closes a position that a workflow or another strategy holds a
part of, that part ends there too, so its Strategy P&L does not go on holding
what was sold. A Close or a Sell of a part is counted as Scalping's own trade. So
is an exit after which a part may still be open: Samco's lists have two sizes, or
the position book does not show your last order yet. The workflow then keeps what
it held until an exit closes all of the position.

All of them work in the mode the page shows: sandbox positions and orders in
analyzer mode, those at your broker in Live mode.

## Sandbox and Live

- Entries follow the analyzer switch, like every action in the app.
- A stop is saved for the mode you were in when you set it, and the list
  shows the current mode's stops. A predefined stop goes to the mode its entry
  went to.
- **The page acts only in the mode it shows.** Telegram, the API or an AI
  client can switch the mode while the page is open. An order, a Close, Close
  All, Cancel All or a change to a stop from a page that still shows the old
  mode is refused: "OpenAlgo is in Live mode now, and this page still showed
  Analyzer. Nothing was sent. Check the page and try again." The page then
  shows the mode OpenAlgo is in, and One-Click goes off, so that your next key
  press is not an order in a mode you did not mean. Turn it on again once you
  have checked the page; F6 and F7 work all the while.
- **The page shows only what belongs to its mode.** A list that OpenAlgo answers
  from the other mode, because the switch was a moment earlier, is not shown and
  not kept. So a sandbox position never stands on the page in Live mode, where
  its Close would be a real order. After a switch the positions are read again
  before you can close one from its row.
- **One-Click goes off when the page only hears of the switch, too**, and a
  message that stays on screen says so. It stays on when you switch the mode on
  this page yourself.
- If the switch comes while an entry is on its way, its predefined stop is still
  set in the mode the entry went to.
- **The monitor watches both modes at once** and exits each position in the
  mode it was opened in: a sandbox position in the sandbox, a Live one at
  your broker. Switching modes does not leave the other mode's positions
  unprotected. The web watches only the current mode.

## Switching brokers, quitting and the next day

- **Switching brokers** is refused while Live positions have a scalping stop or
  target, or scalping orders are not yet settled: "Zerodha still has 1 position
  with a scalping stop or target. They are not moved to another broker. First
  remove the scalping stops and targets, then switch. Nothing was changed." Clear
  them (or close the positions) first. Those of sandbox positions do not block a
  switch.
- **Quitting** asks first when Live positions have a scalping stop or target:
  "1 Live position with a scalping stop or target. They are not checked until
  OpenAlgo opens again." Positions stay at your broker either way; nothing is
  closed.
- **After a restart** the stops are still saved, a trailing stop at its last
  level. Protection resumes when you sign in to OpenAlgo and your broker
  session resumes (or you sign in to the broker again), once the instrument
  list is loaded.
- **Expired contracts**: a stop left on a contract is removed when the
  monitor starts after 03:00 IST on the day after its expiry. It no longer
  counts at a broker switch, a quit or an update. One that expires today
  stays.
- **The next trading day**: exit orders from before the 03:00 IST boundary are
  treated as ended when the monitor starts, and the broker session ends at
  the boundary like every other.
- **Sleep**: a laptop that sleeps checks nothing until it wakes; then the feed
  reconnects at once. Keep the computer awake while positions are protected.

## Differences from OpenAlgo web

| | OpenAlgo web | OpenAlgo Desktop |
| --- | --- | --- |
| When a stop is cleared | When every order of its exit is accepted | When the position book shows the position flat |
| An exit that was accepted, and is then rejected or cancelled | Not followed; the position is open without a stop | The stop is still there, and what did not fill is sent again |
| Modes watched | The current mode only; an exit under way sends nothing more once the mode changes | Both modes; each position exits in its own mode |
| Live exits | Through the order path | `force_live`, never the Action Center, only through the account the stop was set on |
| A Close while a stop's exit is on its way | Sends the part the exit has not sent; the exit sends no more of it | Refused; the exit goes on |
| A second Close while the first has no answer | Refused | Refused |
| A Close after one without a clear answer | A press 3 seconds or more after you were told sends the same quantity again | Sends only what that order does not cover, until the order book or you settle it |
| A stop beside a Close without a clear answer | Waits 30 seconds, then sells what the position book shows | Sells only what that Close does not cover, until it is settled |
| A stop's exit without a clear answer | The stop sends nothing more until you press **Arm again** or save it anew; then for the whole position | The stop protects the rest by itself; the part in doubt again once the order is found not placed |
| Exit orders, and the orders of the Buy and Sell keys | An exit is saved first, and sent also when that fails; the keys' orders are not saved | Saved first; an order that cannot be saved is not sent |
| Who sets the predefined stop | The page, after the order | OpenAlgo, also with the page closed |
| The predefined stop and an order that only takes something off a position | The order's own stop, for the other side, takes the place of the position's | The position's stop stays |
| The predefined stop and an order that is rejected after it was accepted | The order's stop stays | The position's own stop stays; from a flat position the order's stop goes |
| A stop or target left when the position turned round, and an order with nothing ticked that turns it back | Stays, and counts for the new position | Removed before the order goes out, and you are told |
| Only a predefined Target, and an order that adds to a position | The position's own stop is removed | The stop and its trailing stay |
| Only a predefined SL, and an order that adds to a position | The position's own target is removed | The target stays |
| A predefined Target that is no price, as 10 points on a Sell at 8 | Not saved, and neither is the stop-loss beside it | You are told that the target is not set, and why; the stop-loss beside it is set, and a target that is there stays |
| A stop that is hit while your Sell key's order is on its way | Sells the position again | Sells only what that order does not |
| A stop list that could not be read | One message; the page keeps what it showed, or shows no stops | The page keeps what it showed, says so for as long as it lasts, and asks again (#164) |
| A stop the database could not remove after its exit | Off at once; deleted in the background, tried for 13 minutes, and back after a restart if that fails | Goes on protecting; tried again, and you are told |
| A contract the feed refuses | Asked for again after 5, 10, 30 and then every 60 seconds; logged | The same, the row says Not watched, and a `scalping_not_watched` alert |
| A stop after its position is closed with Close | Goes when every order of the Close is accepted | Removed once the Close has filled and the book shows the position flat |
| A quantity added while an exit or a Close is on its way | Stays open without a stop; you are told | Keeps the stop |
| A stop that is hit again within 3 seconds of an exit | Does not fire | Sells what the exit before it did not |
| A stop on an expired contract | Stays | Removed |
| A refused exit | Tried again after 3 seconds, doubling up to 60; you are told after 90 seconds | Tried again after 3, 6, 12 and then every 15 seconds; you are told at the first, once per cause |
| Problems | A message on every page, also on one opened later, and on your alert channels | A message on every page that is open, on your alert channels and on the Health page; the row says it on a page opened later |
| A page that still shows the mode OpenAlgo was in | Its next Close, Cancel All or order goes to the new mode | The request is refused, nothing is sent, and One-Click goes off |
| A list answered from the other mode just as the mode changes | Kept for up to a minute, and shown again in the mode it was asked for | Not kept and not shown |
| Positions after a mode change | Those read up to a minute ago, with Close | Read again before one can be closed from its row |
| When the positions are read | After an order | Also every 20 seconds, so that an order does not wait for the broker |
| An accepted exit while the order book cannot be read | Not followed | Holds the position until the position book has settled it for 30 seconds or, with orders on both sides, the trade book shows its fill; the row says On hold, and you are told |
| F6 or Close when an order has just filled that the position book does not show yet | F6 closes what the book shows, Close what its row shows; both report success | Only what the book shows is closed, and the message says what was not; Close says it of what its row shows |
| A stop saved for a side your last order has just left | Saved | Refused, with what you hold now |
| Positions that could not be read | Shown as none, until something else reads them again | Said to be not read, and asked for again every 5 seconds |
| The day's trades while they are not read | Counted as none, so the MTM leaves out what is booked | Not known: `--`, and Close stays |
| A stop that has trailed, when the dialog is saved | Goes back to the price it was set at | Stays when only the target was changed; else the same, and the dialog says so before, with both prices |
| A carried F&O position that the broker shows as CNC (Nubra) | Not found: a stop that is hit goes without an order, Close All leaves it out | Found: NRML and CNC are one position on the F&O, commodity and currency exchanges |
| An MIS order on F&O at Motilal Oswal, which has one product for it | Sent, and carried to the next day as NRML; the page does not list it, and its stop goes without an order when it is hit | Refused, with nothing sent; the page offers NRML only in Live |
| A stop that gets no prices | Not shown | Marked on the position's row: Not watched, or Not known |

## Developer reference

| Piece | Where |
| --- | --- |
| Page | `src/pages/Scalping.tsx`, `src/components/scalping/` (`SetSLDialog.tsx`, `StopNote.tsx`, `StopsUnavailable.tsx`), `src/hooks/useTrailingSL.ts`, `src/hooks/useStopCleared.ts`, `src/hooks/useModeSwitchedElsewhere.ts`, `src/hooks/useUnderWay.ts` (a row's Close is sent once), `src/lib/scalpingPredefinedStop.ts` (checks the predefined values and puts them on the order; nothing is set here), `src/lib/scalpingRows.ts` (`readPositions` makes the book's figures numbers), `src/lib/scalpingReads.ts` (what a list that has not been read says, and when it is asked for again), `src/lib/scalpingMode.ts`, `src/lib/trading/bookMode.ts` (refuses a list of the other mode), `src/hooks/useModePeriod.ts` (part of each list's query key, so that a mode change and opening the page read it again) |
| Failures in Analyzer | The page leaves a failed order to the server's event, which the app shows. It shows the answer itself when the request was for the other mode, as no order was tried then |
| Routes | `src-tauri/src/server/routes/scalping.rs` (`/scalping/api/*`, the web's paths and bodies) |
| Service | `src-tauri/src/scalping/service/` (resolution, entries, a Close, the scalping list, stops; `mode.rs` for the optional `mode` in a request's body: a 409 that names the stored mode when it is another, and the stored mode when there is none). The scalping list and the stops name the mode they are for in `mode`, also when they are empty. The list has `nrml_only`, the exchanges on which the broker has no MIS, when there are any |
| Predefined levels | An order of the page (`POST /scalping/api/order`) may carry `predefined`: `sl` and `target`, each `{"value", "unit"}` with `PTS` or `PCT`, and `price`, the live price they are measured from; without it OpenAlgo asks for one |
| Stop fields | `GET /scalping/api/sl` and the answer to a save add to the web's row `watched` (the contract's prices are followed now; null while the feed has not answered yet), `last_price_at` (epoch milliseconds of its last price, or null) and `waits_for` (the order the stop is on hold for, in words, or null). `exit_state` (`retrying`, `needs_you`, `needs_you_retrying`, or null) and `exit_message` are the web's |
| Unannounced answers | `"unannounced": true` on an answer to an order, Close or Close All that no order event tells of: nothing reached the order services, or a Close could not be saved. In analyzer mode the page leaves every other message to that event (`tellFailure` in `Scalping.tsx`) |
| Store | `src-tauri/src/scalping/store.rs`: `scalping_sl_state` (one row per symbol, exchange, product and mode, with `version`, `exit_attempt`, `broker`, `broker_account`), `scalping_tracked_symbol`; `scalping/unconfirmed.rs` for the page's unconfirmed orders that versions before 1.0.16 recorded (they are in `exit_attempt` now) and, for the trading day, the numbers of orders whose record is over; `scalping/expiry.rs` for stops on expired contracts |
| Monitor | `src-tauri/src/scalping/monitor/` (`mod.rs`; `consumer.rs`, ticks and syncs; `watch.rs`, keeping the prices coming and the not-watched alert; `writes.rs`, saving trails and exit attempts; `leftover.rs`, an entry that meets the stop of a position closed or turned before; `attempt.rs`, the record of a leg's orders and what it proves; `placing.rs`, the page's orders, written into that record before they are sent; `predefined.rs`, when a predefined stop is set; `reads.rs`, the last read of each position book, whoever read it; `record.rs`, `closing.rs`, `exits.rs`, `sending.rs`; `reconcile.rs`, following the orders, and `blind.rs` while the order book cannot be read (the trade book is read only there, and only for orders on both sides); `retries.rs` for the pauses, `telling.rs` for what the trader is told, `unfinished.rs` for what the row says of an exit that has not got through and for the reminders, `rest.rs` for how a position stands beside its orders and what is left for a stop or a Close, in words, `idle.rs` for why nothing is sent for it whatever is left, `guard.rs` for what is set on it (a stop, a target or both), in words, `held_orders.rs` for the orders that cannot be followed, `one_product.rs` for a broker without MIS on F&O (`Broker::book_product`), and `shares.rs` for what the strategy book is told); a notice travels as `Event::ScalpingStop` to `events/subscribers/socketio.rs`, `messaging/channels/stop_exit.rs` and `scalping/health.rs` |
| Risk rules | `src-tauri/src/risk/`, pure, with the web's `test/risk/vectors.json` as the contract (`tests/fixtures/risk/`) |
| Tests | `src-tauri/tests/it/scalping.rs` (including `an_unreadable_stop_list_is_unavailable_not_empty`) and `tests/it/scalping/` (`watched.rs`, `trails.rs`, `leftover.rs`, `old_stops.rs`, `server_stop.rs`, `read_ahead.rs`, `behind_books.rs`, `dark_books.rs`, `proof.rs` (what proves that an order was placed or filled), `trade_rows.rs` (trade books whose rows name the whole order's quantity), `left_out.rs` (books that leave something out, read through the adapters of IndMoney, Rupeezy, Groww and Tradejini), `carried.rs` (a carried position under the broker's word for it, through Nubra's adapter), `one_product.rs` (a broker with one product for F&O, through Motilal Oswal's adapter), `same_size.rs`, `sequences.rs`, and `three_orders.rs`, a table of generated sequences, also with lost answers, books that cannot be read, orders that rest on both sides meanwhile, restarts and stops set by hand; `one_answer.rs` and `protected_or_told.rs`: what the stop sends and what the trader is told agree; `last_word.rs`: what a message says of the rest stays true, or is corrected; `true_words.rs`: what is told of an order that cannot be followed is what the stop sends; `only_a_target.rs`: a position with a target alone is not said to be protected; `turned_twice.rs`: no level from before two turns counts for the new position; `signed_in.rs`: a price is judged while the database is busy; `unfinished.rs`: an exit that has not got through; `every_way_out.rs`: a stop beside a close from another page; `unseen_fills.rs`: a Close before the fill of an order was seen; `strategy_shares.rs`: what a workflow holds ends with the position), `scalping/monitor/sequence_tests.rs` (every sequence of up to three orders, with five rules after each step: never more sent than held, protected or told, the last word is true, so is the row, and only what is set, or was reached, is named), `tests/it/scalping_page.rs` (the mode); `Scalping.stops.test.tsx`, `src/api/scalping.test.ts`, `useTrailingSL.ack.test.ts`, `SetSLDialog.test.tsx`, `StopNote.test.tsx`, `StopsUnavailable.test.tsx`, `Scalping.unannounced.test.tsx` |
