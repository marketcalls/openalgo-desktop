# Sandbox mode (analyzer mode)

A simulated account beside the real one. With analyzer mode on, every order the
app, an API client, a webhook, a strategy or the Agent sends goes to the
sandbox, which fills it from the broker's live prices and keeps its own funds,
positions and books. It exists so that a trader can check what a strategy, a
webhook or a script really sends before any money is at risk. It is a check of
the order flow, not a forecast of live results.

## Scope

In: the switch, capital and settings, margin, fills, netting, charges,
square-off, settlement, the daily boundary, catch-up, GTT orders, crypto and
the P&L history. Both builds behave the same.

Out: how orders are validated and routed ([Orders](orders.md)), the pages the
books are shown on ([Books, funds, margin and P&L](account.md)), the live feed
([Market data](market-data.md)) and the OpenScript backtester, which does not
use this account.

## Requirements

### Apart from the real account

- **FR-SBX-01** With analyzer mode on, no order, change, cancel, close or GTT reaches the broker; the broker is asked only for market data. (`src-tauri/src/services/order_service.rs`)
- **FR-SBX-02** Every order and book answer from the sandbox says `mode: analyze`, and its order ids are 14 digits starting with the date. (`src-tauri/src/sandbox/orders.rs`)
- **FR-SBX-03** Turning analyzer mode on first catches up on what was missed and then starts filling orders; turning it off stops the sandbox and leaves its books as they are. (`src-tauri/src/sandbox/engine.rs`)

### Capital and settings

- **FR-SBX-04** The account starts with 1,00,00,000 rupees, and the trader can choose 1, 5, 10, 25 or 50 lakh instead. (`src-tauri/src/sandbox/config.rs`)
- **FR-SBX-05** A setting outside its limits, such as leverage above 50x, is refused with the reason and the old value stays. (`src-tauri/src/sandbox/config.rs`)
- **FR-SBX-06** A reset clears the sandbox orders, trades, positions, holdings, GTT orders and P&L history and puts the capital, the settings and the brokerage plan back to their defaults. (`src-tauri/src/sandbox/mod.rs`)
- **FR-SBX-07** A weekly reset, off by default, restores the capital at the weekday and time the trader chose, and cancels resting orders so that none keeps margin. (`src-tauri/src/sandbox/squareoff.rs`)

### Margin

- **FR-SBX-08** An order blocks its value divided by the leverage of its kind when it is placed, and a cancel gives back exactly what was blocked. (`src-tauri/src/sandbox/funds.rs`)
- **FR-SBX-09** An order the available balance cannot carry is refused with "Insufficient funds" and blocks nothing, also when two orders compete for the last funds. (`src-tauri/src/sandbox/placement.rs`)
- **FR-SBX-10** Margin is checked again when an order fills: an exit that would by then open a new position blocks that position's margin, or is rejected with "Insufficient funds". (`src-tauri/src/sandbox/execution.rs`)
- **FR-SBX-11** After any series of fills the margin in use equals what the open positions, the resting orders and the waiting GTTs hold, each counted once; a difference found at a start is put right. (`src-tauri/src/sandbox/funds.rs`)
- **FR-SBX-39** Changing a resting order moves its margin to what the new quantity and price need; a change the balance cannot carry is refused and the order stays as it was. (`src-tauri/src/sandbox/orders/modify.rs`)
- **FR-SBX-40** A fill that turns a position round holds the margin of the quantity it opens, not of the whole order. (`src-tauri/src/sandbox/execution.rs`)

### Fills

- **FR-SBX-12** A MARKET order fills at the ask when buying and at the bid when selling, or at the last traded price when the quote has neither. (`src-tauri/src/sandbox/execution.rs`)
- **FR-SBX-13** A LIMIT order the price already satisfies fills at the last traded price; a resting one fills at its own limit once the price reaches it. (`src-tauri/src/sandbox/execution.rs`)
- **FR-SBX-14** An SL or SL-M order waits for its trigger and then fills at the last traded price, an SL only within its limit. (`src-tauri/src/sandbox/execution.rs`)
- **FR-SBX-41** An SL order whose trigger was touched is a limit order from then on, also after a restart: it fills at its limit without a second touch, and its trigger can no longer be changed. (`src-tauri/src/sandbox/stop_triggers.rs`)
- **FR-SBX-15** An order fills once and in full or not at all, also when several price updates or a cancel arrive at the same moment. (`src-tauri/src/sandbox/execution.rs`)
- **FR-SBX-16** Nothing fills at a price received more than 30 seconds ago or at one outside the day's own high and low; the order waits for a usable price. (`src-tauri/src/sandbox/quotes.rs`)
- **FR-SBX-17** A MARKET order in a symbol that has no price at all, neither from the broker nor from a position held in it, is refused. (`src-tauri/src/sandbox/placement.rs`)
- **FR-SBX-18** A symbol whose feed has been quiet for 30 seconds is quoted from the broker at the order check interval and subscribed again, whatever other symbols are doing. (`src-tauri/src/sandbox/engine.rs`)

### Positions

- **FR-SBX-19** Buying more averages the price, reducing realizes P&L on the part closed, and turning from long to short restarts the average at the fill price. (`src-tauri/src/sandbox/positions.rs`)
- **FR-SBX-20** A CNC sell of more shares than the position and the holdings have together is rejected with the count available, and the rejected order is in the order book. (`src-tauri/src/sandbox/placement.rs`)
- **FR-SBX-21** A close counts as closed only once it fills; one waiting for a price is reported as waiting and asking again, also after a restart, places no second one. (`src-tauri/src/sandbox/positions.rs`)

### The order book

- **FR-SBX-42** The order book lists the day's orders and every older order that is still open, and Cancel All cancels them all. (`src-tauri/src/sandbox/orders.rs`)

### Charges

- **FR-SBX-22** Every fill pays the brokerage of the trader's plan and the statutory charges out of the available balance, and the P&L stays before charges. (`src-tauri/src/sandbox/charge_manager/mod.rs`)
- **FR-SBX-23** A changed plan, or charges switched off, applies from the next fill and never to earlier ones. (`src-tauri/src/sandbox/charge_manager/settings.rs`)
- **FR-SBX-24** The Brokerage Calculator prices a buy and a sell line by line under the same rates, with the net P&L and the points to breakeven. (`src-tauri/src/sandbox/charges/mod.rs`)

### Square-off, settlement and the day

- **FR-SBX-25** At its exchange's square-off time every MIS order is cancelled and every MIS position closed, once; CNC and NRML are left alone. (`src-tauri/src/sandbox/squareoff.rs`)
- **FR-SBX-26** From the square-off time until 09:00 IST an MIS order is refused unless it reduces an open position. (`src-tauri/src/sandbox/placement.rs`)
- **FR-SBX-27** An expiring contract is settled when it stops trading on its expiry day, an index contract at 15:30 IST, and its resting orders are cancelled; one that cannot be settled stays open with its margin and is tried again. (`src-tauri/src/sandbox/expiry.rs`)
- **FR-SBX-28** A CNC position moves to holdings at 00:00 IST the next calendar day: it gives up the margin it held and the balance pays what the shares cost. (`src-tauri/src/sandbox/holdings.rs`)
- **FR-SBX-29** At 03:00 IST the day's realized P&L goes back to zero and positions closed that day leave the position book; the all-time P&L is kept. (`src-tauri/src/sandbox/session.rs`)
- **FR-SBX-30** The day's P&L is saved at 23:59 IST on every trading day. (`src-tauri/src/sandbox/squareoff.rs`)
- **FR-SBX-31** After the app was closed, the next start settles leftover MIS positions at their last price, moves CNC to holdings, starts the new day's P&L and saves the day before, each once. (`src-tauri/src/sandbox/catch_up.rs`)

### GTT orders

- **FR-SBX-32** A GTT holds margin while it waits, an OCO only for its larger leg, and gives it back when it is cancelled or expires. (`src-tauri/src/sandbox/gtt.rs`)
- **FR-SBX-33** A GTT places its order once when the price reaches a trigger, and an OCO then cancels its other leg. (`src-tauri/src/sandbox/gtt/trigger.rs`)
- **FR-SBX-34** A GTT whose order is rejected goes back to waiting with its margin held. (`src-tauri/src/sandbox/gtt/trigger.rs`)

### Crypto

- **FR-SBX-35** A crypto contract's margin, trade value and P&L all include its contract value; prices in dollars are counted as the same number of rupees. (`src-tauri/src/sandbox/funds.rs`)
- **FR-SBX-43** A crypto position keeps the size of its contract, so that one the broker no longer lists still settles at its own size; where the size is not known the position stays open and the position book says why. (`src-tauri/src/sandbox/contract_size.rs`)
- **FR-SBX-44** Crypto prices, triggers and averages are kept, compared and shown in full; Indian prices at two decimals. (`src-tauri/src/sandbox/types.rs`)
- **FR-SBX-36** Crypto trades at any hour: no square-off, no leftover settlement and no 03:00 boundary touches a crypto position, and a day with crypto is saved to the P&L history on weekends too. (`src-tauri/src/sandbox/squareoff.rs`)
- **FR-SBX-37** On `CRYPTO` an order, a target position and a GTT take any multiple of the contract's lot, such as 0.01, counted exactly; every other size, a fraction on another exchange included, is refused and never cut to fit. (`src-tauri/src/quantity.rs`)

### What the trader is told

- **FR-SBX-38** The Sandbox and Analyzer pages state the limits of the simulation: full fills only, P&L before charges, next-day settlement and prices from the broker. (`src/components/sandbox/SandboxModelNote.tsx`)

## Limits and defaults

| What | Value |
| --- | --- |
| Starting capital | 1,00,00,000; choices 1, 5, 10, 25 and 50 lakh and 1 crore |
| Leverage | Equity MIS 5x, equity CNC 1x, futures 10x, option buy 1x, option sell 1x; each 1x to 50x |
| Order check interval (quotes for a quiet symbol) | 5 s; 1 to 30 s |
| P&L update interval | 5 s; 0 to 60 s, 0 is off |
| Feed counted as quiet; price too old to fill at | 30 s; 30 s |
| Longest wait between two re-subscribes of a quiet symbol | 5 minutes |
| MIS square-off (IST) | NSE, BSE, NFO, BFO 15:15; CDS, BCD 16:45; MCX 23:30; NCDEX 17:00; crypto none |
| MIS orders accepted again | 09:00 IST |
| Expiry settlement | At the close on the expiry day, or the next day; options at the last price, or at zero |
| Weekly reset | Never; at 00:00 IST when a weekday is chosen |
| GTT | Expires after 365 days; OCO holds the larger leg, or both; a firing that stalls is released after 60 s |
| Brokerage, equity delivery | The lower of 20 an order and 2.5% |
| Brokerage, equity intraday | The lower of 20 an order and 0.1% |
| Brokerage, futures and options | Futures the lower of 20 an order and 0.03%; options 20 an order |
| Brokerage, crypto | None until the trader enters the venue's fee |
| Charges on 50 shares bought at 2,500 in CNC on NSE | 172.28 |

## Different from OpenAlgo web

- A close or square-off without a price is reported as waiting and is never
  placed twice; the web counts it as closed and places another each time.
- Margin is checked again at the fill, and an order the balance cannot carry is
  rejected; the web fills it and lets the available balance go below zero.
- Feed freshness is judged for each symbol; on the web a price in any symbol
  keeps a stalled one from being quoted.
- A price older than 30 seconds is not filled at; the web does not know when it
  received a price.
- The trade value of a crypto order counts the contract value where the margin,
  the charges and the cost report do; on the web the trade book's own value
  leaves it out.
- P&L history is saved on weekends for a book that held or traded crypto, by
  looking at the book; the web decides it for the whole installation.
- A fractional target position outside crypto is refused; the web cuts it to a
  whole number, so a target of 0.5 closes the position.
- The weekly reset cancels resting orders and GTTs; the web keeps them and
  holds their margin out of the new capital.
- A crypto contract settles at its own broker's time (13:30 IST for CoinDCX
  options); the web settles all crypto at 15:30 IST.

## Related

- [Orders](orders.md), [Books, funds, margin and P&L](account.md),
  [REST API](rest-api.md)
- Scenarios: [sandbox.feature](../bdd/sandbox.feature)
- For traders: [Sandbox mode](../user/sandbox.md),
  [Analyzer mode](../userguide/15-analyzer-mode/README.md)
