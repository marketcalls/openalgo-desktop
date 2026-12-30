# 14 - Positions and Holdings

## Introduction

**Positions** are what you hold from trading today and in open F&O contracts.
**Holdings** are shares in your demat account. This chapter explains both,
the pages that show them, closing positions, and the API calls that read
them.

## Positions or holdings?

| | Positions | Holdings |
| --- | --- | --- |
| What | Today's intraday trades and open F&O contracts | Delivery shares you own |
| Products | MIS, NRML, and CNC bought today | CNC, after settlement |
| How long | Until closed, squared off or expired | Until you sell |
| Page | **Books**, **Positions** | **Books**, **Holdings** |
| API | `/api/v1/positionbook` | `/api/v1/holdings` |

A CNC buy shows in positions on the day you buy and moves to holdings after
settlement.

## Positions

A position is your net quantity in one **symbol, exchange and product**:

| Quantity | Meaning |
| --- | --- |
| Positive (`10`) | Long: you bought more than you sold |
| Negative (`-10`) | Short: you sold more than you bought |
| `0` | Flat: closed today |

`SBIN` MIS and `SBIN` CNC are two different positions.

### The Positions page

Open **Books**, **Positions** in the side menu. On a phone, **Positions** is at
the bottom.

- **Header**: a **Live** badge while prices stream (or **Paused** while the
  page is hidden), **Settings**, **Refresh**, **Export** (CSV) and **Close
  All**. This **Live** is about the prices, in analyzer mode too; the badge at
  the top right of the window says which mode you are in.
- **Summary cards**: **Open Positions**, **Long**, **Short** and **Total
  P&L**.
- **Table**: **Symbol**, **Exchange**, **Product**, **Strategy**, **Qty**,
  **Avg Price**, **LTP**, **P&L**, **P&L %**, and a close button on each open
  row. Click a column header to sort.
- **Settings**: group rows by **Strategy**, **Underlying** or **Underlying &
  Expiry** (with a subtotal per group), and filter by strategy, product (CNC,
  MIS, NRML), direction (Long, Short) and exchange. Active filters show as
  chips above the table.

Prices and P&L update from the live feed; the rows themselves refresh when an
order is placed, filled or cancelled, and when a position is closed. If a
refresh fails, the rows you had stay, with a note such as "As read at 10:15:02;
the refresh at 10:16:40 failed." Choose **Refresh** before you act on them.

### Positions by strategy

Your broker keeps one position per contract. OpenAlgo splits it between your
strategies, and its own pages you place orders from, by the orders each one
sent, in Live and in Sandbox (analyzer mode) separately. The **Strategy** column
shows:

| Tag | Meaning |
| --- | --- |
| A strategy's name | That strategy holds the whole position |
| Charts, Scalping, Option Chain, Holdings, GTT, Calendar Arbitrage or Positions | You placed it from that page of OpenAlgo |
| OpenAlgo | The order came through OpenAlgo without a strategy's name, for example from an API call that left it blank |
| Manual | No order of OpenAlgo explains it: you traded in the broker's own app, or a GTT triggered at the broker |
| EMA Cross + Charts | Two holders share it |
| 3 holders | More than two share it |
| Not confirmed | OpenAlgo cannot say whose this part is: an order it sent has not been seen to fill, or the trade is from before Live and Sandbox were kept apart |
| "Charts" (strategy) | A strategy that is itself called Charts, or like another page, or Manual |
| `--` | The strategies could not be read. The positions themselves are correct; press **Refresh** to try again |

A strategy's name is the one the order carries: a workflow's name, the strategy
name of an API order or a webhook, or an OpenScript run's script and interval.
Two strategies of the same name on one contract show their ids too. The order
that a GTT sends in Sandbox when it triggers belongs to whoever placed the GTT.

Your broker can show another product than the one the order had. Nubra shows an
NRML position in F&O, MCX or currency as CNC. Motilal Oswal shows every F&O
position as NRML, also one bought as MIS, and carries it to the next day. In Live
OpenAlgo knows that these are the same position, here and in **Strategy P&L** of
a workflow.

Point at a tag with a dotted line, move to it with the keyboard or tap it to
see each share or the reason. Shares can point in opposite directions: 100
bought by one strategy and 150 sold by another is a position of -50. If you
sell part of a strategy's quantity in the broker's own app, Manual shows a
negative quantity. Two strategies can also cancel each other out: the broker
then shows 0 and has nothing to close, while each strategy still shows its own
share.

The pages of OpenAlgo and Manual count as one holder: you. When you buy 100
from Charts and sell 40 from Scalping, you hold 60, shown under Charts. When you
sell all 100 from Scalping, the position is closed and reads Charts + Scalping,
with the profit you made. Later orders count first: buy 100 from Scalping the
next day, and the position reads Scalping. When you group by strategy and a
strategy has or had a part too, your part shows the average price and P&L of
your own orders. If you traded it from more than one page and held it overnight,
it shows them only when the recorded orders add up to the broker's P&L, and
`--` otherwise.

In **Settings**, choose **Strategy** under Grouping to see the shares under
each strategy, or pick names under Strategy to see only theirs. Each row is
then one share.

### Orders and trades by strategy

**Order Book** and **Trade Book** have the same **Strategy** column, in Live
and in Sandbox. It names whoever sent the order, in the words of the table
above. Two strategies of one name carry their ids, so that you can filter by
either. A script you run on several symbols is one strategy. Four more things
can stand there:

- **Positions** is an order of the Close button, and **Square-off** one of
  Close All, or of the sandbox's own square-off at the end of the day.
- **Scalping** is also the order that closes a position on which you have set
  a scalping stop or target, whichever Close you press: the scalping terminal
  sends it.
- **Manual** is an order OpenAlgo has no record of sending: from the broker's
  own app, or from a GTT the broker triggered. At Fyers and CoinDCX, Close All
  in Live also reads Manual, because these brokers give OpenAlgo no order
  numbers for it. In Sandbox nothing reads Manual. An order reads Manual only
  after OpenAlgo has looked for its strategy twice, two seconds apart.
- `--` in the Trade Book at 5paisa in Live: 5paisa numbers a trade otherwise
  than its order, so OpenAlgo cannot tell which order it is of. The Order Book
  shows the strategy.

Open **Filters** and pick names under **Strategy** to see only their orders or
trades. The filter is off until you choose one, and off again when you come
back to the page. It works together with the other filters, and the counts
above the table are then those of the strategies chosen. An order whose
strategy is not known yet, or could not be read, stays in view. Export writes
the rows shown, with Strategy as the last column.

**Cancel All** in the Order Book always cancels every open order, whatever the
filters show. The question says how many of them your filters hide.

- A share's average price and P&L come from its own orders. When they do not
  explain the whole share, the figure is `--`, and so is any total that needs
  it. This is usual for Manual when you traded in the broker's own app.
- Without a strategy filter, **Total P&L** is the broker's. With one, it is the
  total of the rows shown, and a line above the table says how many positions
  the filter hides because they are not confirmed.
- The shares are OpenAlgo's own count. The broker's average can differ, so the
  P&L of the shares need not add up to the broker's P&L for the position.
- **Export** writes the rows shown, with a Strategy column.

**One question after an update.** A notice such as "EMA Cross held SBIN before
OpenAlgo kept Live and Sandbox apart. Which was it?" is about trades of an
older version that OpenAlgo could not sort by itself. Choose **Live** or
**Sandbox** once and it goes away. Until you do, those trades count in both, as
they did before.

### Closing a position

**One position**: choose the close button at the end of its row. It always
closes the whole position at the broker: OpenAlgo sends a MARKET order for the
open quantity, in that symbol, exchange and product. When more than one
strategy holds it, or a strategy and you, OpenAlgo asks first and names the
mode (Live or Sandbox), the whole quantity and each holder. It also asks when a
running strategy holds the position, even if nobody else does (see below), and
when OpenAlgo could not read what your running strategies hold. In every other
case it closes at once, also when you placed it from several pages. A message
then says the position was closed, or why not.

**All positions**: choose **Close All**, then confirm. It closes every open
position of the account, whatever your filters show. The question names the
mode, each position and every running strategy that holds one, and says how many
your filters hide. In Live, while a position has a stop from the **Scalping**
page, OpenAlgo closes one position after the other and reads each again first, so
one that your broker shows as closed by then is not sold a second time. If a
position cannot be read, OpenAlgo asks once more after a second; then nothing is
sent for it and the message names it.

**Close All goes by what your broker shows at that moment.** For some seconds
after a position was closed, your broker can still show it, and Close All then
sells it again, which leaves you with a position the other way. Wait until a
position that you or a strategy has just closed is gone from the list, and do not
press **Close All** twice in a row.

**While a question is open** its quantities and holders follow each refresh,
and your answer closes whatever is open by then. If the last refresh failed, it
says since when, and you can still close. Another **Close** you pressed just
before does not replace it: OpenAlgo says afterwards that this one was not
closed, so press **Close** on it again. The question goes away by itself only
when OpenAlgo changes between Live and Sandbox, or when the one position it is
about is already closed. Nothing is sent then, and a message says why.

**Close acts only in the mode you see.** If OpenAlgo was switched between Live
and Sandbox somewhere else, such as on your phone, since the page last
refreshed, **Close** and **Close All** close nothing, say so, and change the
page to the mode OpenAlgo is in.

**Running strategies do not know of your Close.** A strategy that runs on the
**Strategies** page, and an OpenScript strategy that runs in **Charts**, keep
their own count of what they hold. After you close their position here, their
next stop-loss, target, square-off or exit can sell the same quantity again,
which opens a new position the other way. So OpenAlgo asks first, for example:

> EMA Cross is running and still holds this position. It does not know of this
> close: its stop-loss, target or square-off can sell the same quantity again,
> which would open a new position the other way. To avoid that, use Close leg or
> Stop on the page of EMA Cross instead.

| What holds the position | Where to close it |
| --- | --- |
| A strategy on the Strategies page | **Close leg** or **Stop** on the strategy's page |
| An OpenScript strategy in Charts | **Stop** in the **Strategies** panel. It reads your position first and sends nothing when there is none |

**When an order of the strategy is not settled yet**, the question says so, and
what you can do is different:

| What the question says | What is sent on its own, and what to do |
| --- | --- |
| Its entry has not filled completely yet | **Close leg** does not work yet. Press **Stop**: it cancels the rest of the entry and closes what has filled |
| It has already sent an exit | If you close as well, both orders can fill. Look at that exit in the **Order Book** first. If it is cancelled or refused, the strategy still counts the position as its own and can send another exit |
| An order had no answer yet | No stop-loss, target or square-off is sent for it, and **Close leg** and **Stop** cannot close it. See **Unconfirmed Orders** on the **Health** page. If OpenAlgo finds the order after you closed here, the strategy counts the position as its own again |
| OpenAlgo does not watch it | The run could not be read back when OpenAlgo started. Nothing is sent for it, and **Close leg** and **Stop** cannot close it, so close it here or at your broker. OpenAlgo tries again at its next start. If it can read the run back then, the strategy counts the position as its own again and can send the same quantity again, so look at its page |

An OpenScript strategy whose order had no answer sends nothing either until that
is settled. While an order of it only **waits for your approval** in the **Action
Center**, it goes on: it can send more orders, and an exit you approve there after
you closed here sends the same quantity again. Its **Stop** closes nothing in both
cases, so approve or reject what waits first, and press **Stop** then.

You can still go on and close it here. A strategy on the Strategies page then
still sends its own exit later, also when you press its **Stop**: look at
Positions after that, and close what it opened. The question
is the same in Live and in Sandbox, and in Charts for **Close** and **Close all**
in the dock and for **Close position**, **Close half** and **Reverse position**
in a chart's menu. The Agent's card for a close says it as well. **These do not
ask**: the scalping terminal, the close button on the chart's own position line,
a workflow, a message bot and an API client.

**What a close means for a workflow.** A workflow reads what it holds from
**Strategy P&L**. A **Close** ends the share of every strategy there, at the
price it filled at, so the P&L a workflow reads for itself is right afterwards.
A close by the Agent does the same. **Close All** does so in Sandbox; in Live
the broker does not say which orders it sent, so a strategy's intraday share
ends with the day and any other stays until the strategy sells it.

**After Close All in Live, stop or check workflows that sell what they hold.** A
delivery or NRML position still counts as held there, and their exit could sell
it again.

**Stop orders stay.** Closing a position does not cancel the SL and SL-M
orders you have on that symbol. One left behind can trigger later, when you
hold nothing, and open a new position the other way. So after a close,
OpenAlgo reads your order book and names each stop order that is still open,
for example:

> A stop order is still open on SBIN (NSE). SELL 100 MIS, trigger 795.5. If it
> triggers while you hold no position, it opens a new one. Cancel it in the
> order book if you do not want that.

- **A CNC SELL stop** opens nothing: it sells from your holdings. The message
  says so. Keep it if it protects shares you still own.
- **After Close All** one message names the stops on the symbols you had open
  (the first five, then a count). A stop on any other symbol is not named, and
  neither is the stop of a position that the close named as not closed.
- **After Close half** on the chart the message names a stop that is larger
  than what you have left. When it triggers, the rest of it opens a position
  the other way.
- **No message** means that none was left. "Open stop orders could not be
  checked" means that OpenAlgo could not read your orders: look at the order
  book yourself.

The message comes after a close from the Positions page, the chart, the
terminal's dock and the scalping terminal (**Close**, **Close All** and F6), in
Live and in Analyzer mode. **These show nothing**, so look at the order book
yourself:

- a close from the chart that waits in the Action Center (Semi-Auto), also
  once you approve it;
- a close in Analyzer mode that waits for a price, when it fills later;
- a close by a strategy, a workflow, the Agent, a message bot or an API client;
- GTT triggers, which stay too: look at the **GTT** tab of the order book.

From the API, `closeposition` closes every open position:

```json
{"apikey": "<APIKEY>", "strategy": "EOD"}
```

```json
{"closed_positions": 15, "failed_closures": 0, "message": "Closed 15 positions", "mode": "analyze", "status": "success"}
```

With nothing open: `{"message": "No open positions to close", "status": "success"}`.

To close or resize one position from code, send a smart order with
`position_size` 0 or the size you want ([chapter 12](../12-smart-orders/README.md)).

In Semi-Auto mode, closing from the API is refused ("Close position operation
is not allowed in Semi-Auto mode..."); close from the Positions page, or
switch to Auto.

In analyzer mode, a close needs a price. If the sandbox has no usable price
for a symbol, the close order waits and fills as soon as one arrives; the
answer says so, for example "Closed 0 positions (1 close order waiting for a
price)". Asking again does not place a second close.

### Position fields from the API

```json
{
  "symbol": "SBIN",
  "exchange": "NSE",
  "product": "MIS",
  "quantity": 8,
  "average_price": 954.1,
  "ltp": 954.1,
  "pnl": 0.0,
  "pnlpercent": 0.0
}
```

| Field | Meaning |
| --- | --- |
| `symbol`, `exchange`, `product` | Which position |
| `quantity` | Net quantity: positive long, negative short |
| `average_price` | Average entry price |
| `ltp` | Last traded price |
| `pnl`, `pnlpercent` | Profit or loss in rupees and percent |

These are the fields the Positions page reads. The example is from analyzer
mode, whose answer also carries `today_realized_pnl`, `unrealized_pnl` and a
few others.

To read one position's quantity, `openposition`:

```json
{"apikey": "<APIKEY>", "strategy": "Check", "symbol": "INFY", "exchange": "NSE", "product": "MIS"}
```

```json
{"mode": "analyze", "quantity": -3, "status": "success"}
```

`quantity` is 0 when there is no position.

## Holdings

Holdings are delivery shares in your demat account: bought with CNC and
settled.

### The Holdings page

**Books**, **Holdings** in the side menu (the page is titled **Investor
Summary**).

- **Summary cards**: **Total Holding Value**, **Total Investment Value**,
  **Total Profit and Loss**, **Total PnL Percentage**.
- **Table**: **Trading Symbol**, **Exchange**, **Quantity**, **Avg Price**,
  **LTP**, **Product**, **Profit and Loss**, **PnL %**, and on each row
  **Add** and **Exit**, which open an order ticket to buy more or sell, filled
  in with the symbol and quantity.
- **Refresh** and **Export**.

With a crypto broker (Delta Exchange or CoinDCX) there are no holdings: the menu entry
is hidden and the page opens the dashboard.

### The holdings answer

```json
{
  "status": "success",
  "data": {
    "holdings": [],
    "statistics": {
      "totalholdingvalue": 0.0,
      "totalinvvalue": 0.0,
      "totalpnlpercentage": 0.0,
      "totalprofitandloss": 0.0
    }
  }
}
```

Each holding carries its symbol, exchange, quantity, product, P&L and P&L
percent.

## P&L

### Positions

```
Long:   P&L = (LTP - average price) x quantity
Short:  P&L = (average price - LTP) x |quantity|

Long 100 SBIN at 620, LTP 625:   (625 - 620) x 100 = +500
Short 50 SBIN at 630, LTP 625:   (630 - 625) x 50  = +250
```

Once a position is partly or fully closed, the closed part's profit is
realized and shows in the dashboard's **Realized P&L**.

### Holdings

```
P&L   = (LTP - average price) x quantity
P&L % = (LTP - average price) / average price x 100
```

## Automatic MIS square-off

- **Live**: your broker squares off MIS positions at its own cut-off time,
  which varies by segment. Check your broker's times, and close positions
  yourself if your strategy needs a definite exit.
- **Analyzer mode**: the sandbox squares off MIS positions at the times in
  **System**, **Sandbox**: NSE, BSE, NFO and BFO at 15:15 IST, CDS and BCD at 16:45,
  MCX at 23:30 and NCDEX at 17:00 by default. Crypto has no square-off.

## Converting products

OpenAlgo has no API call to convert a position from MIS to NRML or CNC. Use
your broker's app or terminal, where your broker allows it, before its
square-off time.

## In analyzer mode

Positions and holdings come from the sandbox, not your broker:

- a CNC buy moves to sandbox holdings at 00:00 IST the next calendar day,
  weekends and holidays included;
- closed positions leave the position book;
- sandbox P&L is shown before charges; brokerage and statutory charges
  (on a crypto venue, only the venue fee you set) are taken from the
  sandbox balance at each fill and shown beside it.

See [Sandbox mode](../../user/sandbox.md).

## Good practice

**Positions**

- Check positions at the start and end of every day.
- Know your stop-loss before you enter.
- Close MIS positions yourself before the broker's cut-off.
- Use smart orders in automated systems, so a repeated alert cannot double a
  position.

**Holdings**

- Review them regularly.
- Remember holdings are not squared off: an Exit is a sell you place.

API reference: [positionbook](../../api/account-services/positionbook.md),
[holdings](../../api/account-services/holdings.md),
[openposition](../../api/order-information/openposition.md),
[closeposition](../../api/order-management/closeposition.md).

---

**Previous**: [13 - Basket orders](../13-basket-orders/README.md)

**Next**: [15 - Analyzer mode](../15-analyzer-mode/README.md)
