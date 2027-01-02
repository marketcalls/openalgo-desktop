# Orders

Everything that places, changes or cancels an order: the REST API, the pages,
the option chain and chart, strategies, OpenScript runs, Flow and the Agent. A
trader relies on two things here above all: an order is sent once, and the app
says plainly what became of it.

## Scope

In: regular, smart, basket, split and options orders, modify and cancel, closing
positions, validation, order sizes, the outcome of a placement, the reconciler,
Semi-Auto and the Action Center, GTT. Both builds behave the same.

Out: how sandbox mode fills an order ([Sandbox mode](sandbox.md)), the books and
funds ([Account](account.md)), what a strategy decides to trade
([Strategies](strategy-module-rms.md)), and the request and reply formats
([REST API](rest-api.md)).

## Requirements

### Where an order goes

- **FR-ORD-01** One request is one decision: whether it goes to the broker, to sandbox mode or to the Action Center is read once, and every leg and chunk follows it even when the setting changes meanwhile. (`src-tauri/src/services/order_router.rs`)
- **FR-ORD-02** In analyzer mode no order request reaches the broker. (`src-tauri/src/services/order_router.rs`)
- **FR-ORD-03** When the app cannot read whether analyzer mode is on, an order is refused and nothing is sent. (`src-tauri/src/services/order_router.rs`)
- **FR-ORD-04** An order that belongs to a Live strategy, an OpenScript run, scalping protection or the Action Center goes only through the broker and account it was opened on. (`src-tauri/src/services/live_owner.rs`)

### Kinds of order

- **FR-ORD-05** A regular order that the broker accepts returns the broker's order id. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-06** A smart order trades only the difference between the open position and the target position, and nothing when they already match; with no position and a target of 0 it places its own quantity, as on the web. (`src-tauri/src/services/order_service/smart.rs`)
- **FR-ORD-07** A position that cannot be read is never taken as zero: the smart order or close is refused and nothing is sent. (`src-tauri/src/services/order_service/smart.rs`)
- **FR-ORD-08** A basket sends its BUY legs before its SELL legs and reports a result for every leg. (`src-tauri/src/services/batch_order_service.rs`)
- **FR-ORD-09** A split order sends full chunks and then the remainder, at most 100 orders; a larger split is refused before anything is sent. (`src-tauri/src/services/batch_order_service.rs`)
- **FR-ORD-10** An options order finds its contract from the underlying, expiry and offset (ATM, ITM1 to ITM50, OTM1 to OTM50), and a multi-leg order takes 1 to 20 legs. (`src-tauri/src/services/options_order_service.rs`)
- **FR-ORD-11** An order can be modified or cancelled by its id, and the Modify form starts from the exact price the order was placed at. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-12** Cancel all cancels every open and trigger-pending order, and names those that could not be cancelled. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-13** Close position squares off every open position, and an answer of success means none was left out. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-37** A close from the app's pages (Positions, the chart, the terminal's dock, scalping and F6) cancels no other order. It tells the trader once which SL and SL-M orders are still open on what was closed, or that they could not be checked; it says nothing when there is none. After Close half on the chart it tells of the stops larger than what is left. The same in Live and in sandbox mode. (`src/lib/trading/restingStops.ts`)
- **FR-ORD-36** The order ticket shows the product its order is sent with, for crypto too, where it can be changed between NRML and MIS. (`src/components/trading/PlaceOrderDialog.tsx`)

### Validation and size

- **FR-ORD-14** An order with a missing field, a field the order endpoint does not know, an unknown exchange, action, product or price type, or a negative price is refused before it is sent. (`src-tauri/src/services/schemas.rs`)
- **FR-ORD-15** A size is never cut or rounded to make it fit: a fraction where whole units are traded, or more than 2,147,483,647, is refused, in live and in sandbox mode. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-16** A live crypto order can carry a fractional size, such as 0.0005 BTC, and it reaches the exchange and the books exactly, as a basket leg and as the last order of a split too; sandbox mode takes any multiple of the contract's lot, but a split there and a live GTT take whole units only. (`src-tauri/src/services/order_service.rs`)

### The outcome of a placement

- **FR-ORD-17** Every placement ends as accepted, refused or uncertain; an order whose answer was lost is uncertain, never refused. (`src-tauri/src/brokers/common/outcome.rs`)
- **FR-ORD-18** An uncertain order is answered with status 502 and a message to check the order book, and it is announced as unconfirmed, not as failed. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-19** An order that never left the computer is refused plainly, so the trader may place it again. (`src-tauri/src/brokers/common/outcome.rs`)
- **FR-ORD-20** After a split chunk with no definite answer the rest of that split is held, and the reply says which were not sent. (`src-tauri/src/services/batch_order_service.rs`)
- **FR-ORD-21** No order is ever sent again on its own while its outcome is unknown: a stop that keeps being hit does not send a second exit. (`src-tauri/src/services/order_reconciler/mod.rs`)

### When the caller goes away, OpenAlgo is quit or it dies

- **FR-ORD-38** A request is carried out to its end when the page, program or device that sent it goes away before the answer: every order of it is sent and recorded. Only live updates, long polls and downloads end with their reader. (`src-tauri/src/server/run_to_end.rs`)
- **FR-ORD-39** A quit starts nothing new and waits up to 18 seconds for the orders on their way: a request is answered and recorded, and a strategy or a scalping stop that is closing its position sends and records every exit order; with nothing on its way it takes no time. (`src-tauri/src/state.rs`)
- **FR-ORD-40** A strategy order that was on its way when OpenAlgo died is unconfirmed after the restart and never sent again on its own: it is looked for in the order book, and stays held for the trader where the broker's book shows order tags and OpenAlgo no longer knows this one's (Zerodha, Angel One, Kotak, XTS). (`src-tauri/src/strategy/reconcile.rs`)
- **FR-ORD-41** A strategy's Live entry of an earlier day that the broker never confirmed is held until the trader decides: that day's books no longer show it, and its shares may be in the holdings. (`src-tauri/src/strategy/reconcile.rs`)
- **FR-ORD-42** An order of a strategy run or a scalping stop is looked for only in the books of the account it was sent through; under another account it stays listed as unconfirmed. (`src-tauri/src/strategy/reconcile.rs`, `src-tauri/src/scalping/monitor/reconcile.rs`)

### The reconciler

- **FR-ORD-22** The reconciler settles an uncertain order from the broker's order book, by the app's own order tag where the broker reports it, else only when exactly one order fits; it never guesses between two. At an XTS broker the order book itself shows whether tags are reported, and an order placed by hand is never taken. (`src-tauri/src/services/order_reconciler/mod.rs`)
- **FR-ORD-23** A lost answer has the order book read at once, and while order updates may have been missed, new automated entries wait and exits still go. (`src-tauri/src/services/order_reconciler/mod.rs`)
- **FR-ORD-24** An uncertain live order that the books do not show stays held, with one critical alert and an entry on the Health page; in sandbox mode it is released after 4 reads over at least 20 seconds. (`src-tauri/src/services/order_reconciler/mod.rs`)
- **FR-ORD-25** The trader can release a held order as not placed, and is refused while the broker's answer to it is awaited, or the order book or trade book shows an order that may be it or cannot be read. (`src-tauri/src/services/order_reconciler/held.rs`)
- **FR-ORD-26** The claim on an uncertain exit survives a restart, and an exit that cannot be written down first is not sent. (`src-tauri/src/services/order_reconciler/mod.rs`)

### Semi-Auto and the Action Center

- **FR-ORD-27** In Semi-Auto mode a new order from an API client waits in the Action Center instead of being sent, in analyzer mode too; its stored copy holds no API key. (`src-tauri/src/services/order_router.rs`)
- **FR-ORD-28** In Semi-Auto mode an API client's request to modify, cancel or close live is refused with status 403; the trader does these on the pages. (`src-tauri/src/services/order_service.rs`)
- **FR-ORD-29** An approval sends the order once, also when two approvals arrive together; a rejected order is never sent. (`src-tauri/src/services/action_center_service.rs`)
- **FR-ORD-30** An approved order whose answer was lost shows "Status unclear" with a warning not to place it again, and cannot be sent again from the Action Center. (`src/pages/ActionCenter.tsx`)
- **FR-ORD-31** When the app cannot read whether orders need approval, it sends nothing and answers with status 503. (`src-tauri/src/services/order_service.rs`)

### GTT orders

- **FR-ORD-32** A GTT is SINGLE or OCO, for CNC or NRML only; an OCO needs both triggers and both limit prices. (`src-tauri/src/services/schemas.rs`)
- **FR-ORD-33** Live GTT orders work with nine brokers; at any other broker the request is refused with status 501. A kind of GTT the broker does not have is refused before anything is sent (Firstock: SINGLE; IndMoney, Pocketful: OCO). (`src-tauri/src/services/gtt_service.rs`)
- **FR-ORD-34** A GTT placement with no definite answer is never reported as refused, and an approval of it stays unconfirmed. (`src-tauri/src/services/gtt_service.rs`)
- **FR-ORD-35** The GTT book lists the active triggers, and with `status=all` the finished ones after them. A broker that lists none (Firstock) answers 501 and says where to look, never an empty book. (`src-tauri/src/services/gtt_service.rs`)

## Limits and defaults

| What | Value |
| --- | --- |
| Actions | BUY, SELL |
| Price types | MARKET (default), LIMIT, SL, SL-M |
| Products | MIS (default), NRML, CNC; options orders MIS or NRML |
| Largest quantity | 2,147,483,647 |
| Orders in one split, or in one options leg | 100 |
| Legs in an options multi-order | 1 to 20 |
| Live basket | Batches of 10 orders, 1 second apart |
| Live split | 100 milliseconds between chunks |
| Order book check while automation has open orders | Every 5 seconds |
| An order matched by its details | Placed at most 60 seconds earlier by the broker's clock |
| Release of an absent sandbox order | 4 reads over at least 20 seconds |
| Automatic release of an absent live order | After 10 minutes, and only with no such order or trade and an unchanged position |
| Live GTT brokers | Angel One, Dhan, Firstock (OCO only, no GTT book), Fyers, IndMoney, Pocketful, Rupeezy, Upstox, Zerodha |

The order tag is read back from Zerodha, Angel One and Kotak Securities.

## Different from OpenAlgo web

- A lost answer is reported as "may have been placed" (502) and never as a
  failure, so no trader or strategy places the same order twice.
- A size is refused where the web would cut it to whole units. A live crypto
  split of 2.5 in orders of 1 sends 1, 1 and 0.5; the web sends 1 and 1.
- A split stops after a chunk with no definite answer.
- A close from a page tells which stop orders are still open on the symbol.
- A strategy's or script's orders are bound to the broker account they were
  opened on, because the desktop keeps several brokers' keys.

## Related

- Scenarios: [orders.feature](../bdd/orders.feature),
  [order_outcomes.feature](../bdd/order_outcomes.feature),
  [action_center.feature](../bdd/action_center.feature),
  [gtt_orders.feature](../bdd/gtt_orders.feature)
- Contributors: [order-outcomes.md](../port/order-outcomes.md)
- API clients: [REST API reference](../api/README.md)
