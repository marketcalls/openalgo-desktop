# Books, funds, margin and P&L

What the trader has and owes: today's orders and trades, open positions,
holdings, funds, the margin and charges of a trade, and how the day's P&L ran.
The Dashboard, Order Book, Trade Book, Positions, Holdings and PnL Tracker pages
show it; API clients read the same books, and exits are sized from them.

## Scope

In: reading the books and funds in Live and in analyzer mode, the figures
computed from them, the pages, CSV exports, and what is shown when a read fails.
Both builds behave the same.

Out: placing, changing and cancelling orders ([Orders](orders.md)), how sandbox
mode keeps its account ([Sandbox mode](sandbox.md)), the strategies' own books
([Strategies](strategy-module-rms.md)), and the feed the live prices come from
([Market data](market-data.md)).

## Requirements

### Which account is read

- **FR-ACC-01** In Live mode the books and funds come from the broker that is logged in, in analyzer mode from sandbox mode; when the mode cannot be read, the request is refused. (`src-tauri/src/services/account_service.rs`)
- **FR-ACC-02** A book the broker did not deliver is an error with the reason, never an empty book, and a position whose size cannot be read is never shown as closed. (`src-tauri/src/services/account_service.rs`)

### The books

- **FR-ACC-03** The order book lists every order of the day with its status, and counts the buy, sell, completed, open and rejected ones. (`src-tauri/src/services/account_service.rs`)
- **FR-ACC-04** An order's status names the average price it traded at once it is complete: the average over its fills where the trade book lists each fill. (`src-tauri/src/services/account_service.rs`)
- **FR-ACC-05** Open position answers the size held in one symbol, exchange and product, negative when short and 0 when there is none. (`src-tauri/src/services/account_service.rs`)
- **FR-ACC-06** Holdings carry the broker's own totals where it reports them, else totals worked out from the rows. (`src-tauri/src/brokers/types.rs`)
- **FR-ACC-07** Funds show the available cash, the collateral, the realized and unrealized P&L and the margin in use. (`src-tauri/src/services/account_service.rs`)

### Margin and charges

- **FR-ACC-08** The margin of a set of orders is the broker's own figure for all of them together; an order whose symbol is unknown refuses the whole request by name. Where the broker states the charges, the reply carries them as `total_charges` (Arrow and Nubra). (`src-tauri/src/services/market_data_service.rs`)
- **FR-ACC-09** The charges of a trade can be asked for before it is placed, line by line, in either mode and without a broker, under the brokerage plan the trader saved. (`src-tauri/src/services/charges_service.rs`)

### The pages

- **FR-ACC-10** Orders, trades and positions refresh by themselves when an order is placed, changes status at the broker, or the connection to the app comes back; a burst of such events makes one refresh. (`src/hooks/useOrderEventRefresh.ts`)
- **FR-ACC-11** The price and P&L of an open position move with the feed; a closed position keeps its final figures. (`src/hooks/useLivePrice.ts`)
- **FR-ACC-12** Cancel and Modify are offered on orders that are still working, a stop waiting for its trigger included, and on no others. (`src/pages/OrderBook.tsx`)
- **FR-ACC-13** A squared-off position stays listed with its P&L and cannot be closed again. (`src/pages/Positions.tsx`)
- **FR-ACC-14** Cancel All asks before it sends anything. (`src/pages/OrderBook.tsx`)
- **FR-ACC-15** When a book cannot be read, its page says so in place of the table, never that there are no orders, trades or positions. (`src/pages/OrderBook.tsx`)
- **FR-ACC-20** After a switch between Live and analyzer mode, the books, the GTT tab, the Dashboard and the PnL Tracker drop the other mode's rows and figures at once and read again; when that read fails they show `--` or the reason, never the other mode's money. (`src/hooks/useRequestGeneration.ts`)

### Positions by strategy

- **FR-ACC-21** Positions names who holds each position, in Live and in the sandbox: a strategy, the page of OpenAlgo the trader placed the order from, several with the quantity of each, or Manual for what no order of OpenAlgo explains; it groups, filters and exports by strategy. The pages count as one holder, the trader. What nobody is confirmed to hold is said to be so, and a share shows an average price and P&L only when they are known to be true, otherwise `--`: never a profit of an earlier day as today's. (`src-tauri/src/services/position_strategies_service.rs`)
- **FR-ACC-22** Close ends the whole position at the broker, so it asks first when a strategy and another holder share it, naming the mode, the quantity and each share. The question follows the position while it is open. (`src/components/books-a/useCloseQuestion.ts`)
- **FR-ACC-23** Close and Close All act only in the mode whose positions are on the page. If OpenAlgo is in the other one by then, nothing is sent, the trader is told, and the page changes to it. (`src-tauri/src/services/ui_order_service.rs`)
- **FR-ACC-24** What a strategy traded is counted in Live and in the sandbox apart, an intraday position ends with its day, and a Close by the trader or the Agent ends it for every strategy that held it, at its fill price. What filled of an order counts, also when the rest was cancelled or rejected. An order whose answer was lost counts once OpenAlgo finds it in the broker's order book, when a strategy on the Strategies page or an OpenScript strategy sent it; one of a workflow or an API client does not. The order of a triggered sandbox GTT counts for whoever placed the GTT. (`src-tauri/src/strategy/book/mod.rs`)
- **FR-ACC-25** An update changes no figure a strategy reads: a position of an older version that cannot be told to be Live or sandbox counts in both, as before, until the trader says once which it was. (`src-tauri/src/strategy/book/undecided.rs`)

- **FR-ACC-26** While a running strategy or a running OpenScript strategy holds a position, a close from the Positions page or from Charts asks first, also with one holder: it names the strategy, says that its next exit can send the same quantity again, and says where to close the position instead. Close All names every one of them. It also asks while an order of the run has not filled completely, has no answer or waits for approval, and for a run that could not be read back after a start, in the contracts that run traded. It then says what is true in that state: what the run can still send, and whether anything there can close the position. This goes by what the run itself holds, and what cannot be read is asked about, never passed over. A question that is open is never replaced by another; the later one is named as not closed. The scalping terminal does not ask. (`src-tauri/src/services/running_positions.rs`)
- **FR-ACC-27** In Live a strategy's share is in the position its broker shows, whatever product the order named: Nubra shows a carried derivative as CNC, and Motilal Oswal carries every F&O order and shows it as NRML. Positions names the strategy there, Close asks first while a running one holds the position, a Close or a stop ends a workflow's share, and a share of a position that is carried is held the next day too. Shares that are owned, an intraday position at a broker that has them, and the sandbox's products stay positions of their own. (`src-tauri/src/strategy/book/products.rs`, `src-tauri/src/services/running_positions.rs`)
- **FR-ACC-28** Order Book and Trade Book name who sent each order, in Live and in the sandbox: a strategy, or the page of OpenAlgo the trader placed it from, in the words of Positions. Manual is only an order OpenAlgo has no record of sending, and is said after OpenAlgo has looked twice; until then, and when the names cannot be read, the page says so. Both books filter and export by strategy. An order whose sender is not known stays in view, and Cancel All says how many open orders the filters hide. (`src-tauri/src/services/order_strategies_service.rs`, `src/components/books-b/useOrderStrategies.ts`)
- **FR-ACC-29** Every order that closes a position is named after who sent it: Positions for Close, Square-off for Close All and the sandbox's own square-off, Scalping for the scalping terminal, and the Agent by its own name. For Close All in Live only the name is recorded; what a strategy holds is counted as before. Fyers and CoinDCX answer no order numbers for Close All, so there it reads Manual. (`src-tauri/src/services/order_service/close_all.rs`)

### P&L Tracker

- **FR-ACC-16** The PnL Tracker draws the day's P&L minute by minute from today's trades, the open and carried positions and 1-minute candles, with its highest and lowest point and the drawdown. What it could not read, the carried positions or the candles of a symbol, it names on the page and in the reply. (`src-tauri/src/services/pnl_tracker_service.rs`)
- **FR-ACC-17** Each position is counted once: a carried one, a converted one and an intraday trade in the same contract are neither merged nor doubled. (`src-tauri/src/services/pnl_tracker_service.rs`)
- **FR-ACC-18** The day's percentage is read against the account's margin in Live mode and the sandbox capital in analyzer mode; when neither is known, no percentage is shown. (`src-tauri/src/services/pnl_capital.rs`)

### Exports

- **FR-ACC-19** Order Book, Trade Book, Positions and Holdings export the rows on the page as a CSV file named with the date in India, a loss is a number in it, and no cell can run as a formula in a spreadsheet. (`src/lib/utils.ts`)

## Limits and defaults

| What | Value |
| --- | --- |
| Refresh after an order event | 500 milliseconds after the first, one for a burst |
| A live price counts as fresh for | 5 seconds |
| Quotes when the feed gives no price | Every 30 seconds |
| Pages pause live prices | 5 seconds after the tab is hidden |
| Start of the P&L chart | 09:15 IST |
| Margin not offered by the app | HDFC Securities, Nuvama and Rupeezy (404) |

## Different from OpenAlgo web

- A margin request with an unknown symbol is refused; the web leaves that order
  out and gives the total of the rest.
- An order filled in parts answers the average over its fills; the web can
  answer one fill's price.
- Positions keeps the rows last read when a refresh fails, with a note; the web
  shows the error in their place.
- A symbol closed by a workflow's Close Positions node ends the shares of every
  strategy in it, like Close, in Live too; the web's book keeps them there.
- Close asks first while a running strategy holds the position, and Close All
  names those strategies; the web closes at once.
- What filled of a cancelled, rejected or open order counts for its strategy;
  the web counts an order only once it is complete or partly filled by name.
- A close by the Agent ends the shares of every strategy in the position; on
  the web it stays the Agent's own trade.
- The question about positions of an older version covers closed ones with a
  profit or loss too; the web has a command for those.
- The P&L Tracker reads its percentage against the account's real capital; the
  web always divides by 1,00,000.
- The P&L Tracker keeps two products in one contract apart; the web merges them.
- The P&L Tracker says what it could not read, on the page and in two added
  fields of its reply (`positions_read`, `symbols_left_out`); the web leaves it
  out without a word.

## Related

- Scenarios: [account.feature](../bdd/account.feature)
- For traders:
  [Positions and holdings](../userguide/14-positions-holdings/README.md),
  [PnL Tracker](../userguide/24-pnl-tracker/README.md)
- API clients: [Account services](../api/README.md)
