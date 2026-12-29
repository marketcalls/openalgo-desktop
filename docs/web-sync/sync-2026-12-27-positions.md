# OpenAlgo web pull request 2972: positions by strategy (1.0.16)

Ported on 27 December from the open pull request marketcalls/openalgo#2972 at
`7ac002ca3`, on top of web `08a402652`, and brought to its merged form on
28 December: **merged on the web as `522b777f5`** (28 December, 14:19 IST, one
squashed commit). The end state here was compared with that commit, not with
the branch.

What the pull request gained after `7ac002ca3`, all carried:

| Web commit | What it changes |
| --- | --- |
| `a94bf1f8a` | Page lint and test setup |
| `ae2335528` | An order from Charts, Scalping, Option Chain, Holdings, GTT, Calendar Arbitrage or Positions goes by that page's name; Manual is only what no order of OpenAlgo explains, and an order without a strategy is OpenAlgo's own. The order of a triggered sandbox GTT belongs to whoever placed the GTT |
| `a82873427` | OpenAlgo's own pages count as one holder |
| `25c6cfd5d` | A share shows an average price and P&L only when they are known to be true |
| `cfe43b119` | The pages' own average and P&L beside a strategy |
| `7a87e59d9`, `4126f19f4` | Two strategies of one name on one contract carry their ids, so Close asks |
| `4a38381c1` | The time limit of one of its tests |

## What came over

| Web | Desktop |
| --- | --- |
| Positions page: Strategy column, group, filter, shares, the question before Close, the question about old records (`frontend/src/pages/Positions.tsx`, `components/books-a`, `lib/positionStrategies.ts`) | The same files under `src/` |
| `GET /positions/strategies`, `POST /positions/strategies/undecided`, `mode` on `/close_position` and `/close_all_positions` (`blueprints/orders.py`) | `src-tauri/src/server/routes/orders.rs`, `services/ui_order_service.rs` |
| `services/position_strategies_service.py` | `src-tauri/src/services/position_strategies_service.rs` and its folder: `settle.rs` (the order book), `pages.rs` (what OpenAlgo's pages hold), `names.rs` |
| `gtt.triggered` says whose order it placed (`sandbox/gtt_manager.py`) | `events::TriggeredOrder`, `sandbox/gtt/trigger.rs` |
| `mode` in each placed row of a split options order (`services/place_options_order_service.py`, `services/options_multiorder_service.py`, `75db433a2`) | `services/options_order_service.rs`, `place_split` |
| `database/strategy_book_db.py`, `strategy_book_migration.py`, `strategy_book_undecided.py`, `subscribers/strategy_book_subscriber.py` | `src-tauri/src/strategy/book/` |
| `upgrade/migrate_strategy_book_modes.py` | Migration `111_strategy_book_modes`, and `strategy/book/sorting.rs` once after the start |
| Strategy P&L node: one mode, `mode` and `undecided_legs` in its answer | `src-tauri/src/flow/nodes/books.rs` |
| A sandbox reset clears the sandbox book; an order update that carries one fill only | `sandbox/`, `events/mod.rs` |
| `services/openscript_books.py` | Nothing to do: a run's totals here come from the run's own fills, which are of one mode |

**One answer under `/api/v1` changed**, exactly as on the web: in a split
`optionsorder`, and in the `split_results` of `optionsmultiorder`, each row of
an order that was placed says the `mode` it was sent in, `analyze` or `live`.
The fixture `optionsorder/atm_ce_buy_with_splitsize` was edited by hand for it
(`tests/fixtures/web/INDEX.md`). The WebSocket did not change.

## The faults the desktop had too

Seen failing on the code of 1.0.15 (`flow/nodes/data_tests/strategy_modes.rs`):

1. A workflow tried in the sandbox and then run in Live read both trades as
   one position, so an exit built on its Strategy P&L acted on sandbox shares.
2. After Close on the Positions page a workflow's Strategy P&L still read the
   position as open, in Live and in the sandbox. This is the strategy book only:
   a strategy of the Strategies page and an OpenScript run keep their own count,
   which a close does not reach (see below).
3. Close and Close All acted in whichever mode OpenAlgo was in, not the one
   the page showed.

## The figures are the web's

- Every call that the web's own tests make on the strategy book, 312
  histories with the answers the web gave, is replayed on ours, and so are 40
  random order histories and 1,200 throws of the web's dice test for the pages'
  newest orders (`src-tauri/tests/fixtures/strategy_book/`). All were recorded
  on 28 December from the web at `522b777f5`.
- The Strategy P&L goldens were recorded from the web's node at `7ac002ca3`; the
  node did not change after it.
- Not replayed: a second user (a desktop has one trader) and the Python
  strategies' rows.

## What differs, and why

- **A close is marked where it is sent.** The web reads it from the order: the
  name "UI Exit Position" with a quantity and a target of 0, an order named
  by `position.closed`, or a square-off that left the sandbox position flat.
  Here the code that closes a position tells the book so with one event,
  `PositionClosing`, which names every order of the exit. An exit sent in
  several orders ends each leg part by part, the last order taking what is
  left. An API caller who sends such an order himself closes nothing in the
  book. The Agent's close is marked too: on the web it is the Agent's own
  trade, so the strategy keeps its leg and the Agent gets one the other way.
- **Close asks first while a running strategy holds the position**, also with
  one holder, and Close All names those strategies: a run does not know of a
  close, and its next exit can send the same quantity again. The page reads this
  from `GET /positions/running` (desktop only), which asks the strategy engine
  and the OpenScript runner, not the strategy book. Each position comes with how
  far the run is with it, because an order without an answer, or a run that could
  not be read back, sends nothing and cannot be closed there, and the question
  has to say so. The web closes at once. That
  a run itself takes such a close into account is planned for 1.0.17.
- **A Live leg is kept under the product of the broker's books.** The web keys it
  by the product of the order. At Nubra, which shows a carried derivative as CNC,
  and at Motilal Oswal, which shows every F&O position as NRML, that is in no row
  of the position book: Positions says Manual and a close does not end the leg.
  A leg that an older version kept under MIS is brought to the right one with the
  next order or close of its contract on the same day. One of an earlier day
  reads 0, because nothing says which broker had it.
- **What filled of an order counts, whatever its status.** The book here takes the
  filled quantity of a cancelled, rejected or open order, at the average price
  the broker names, never at the limit price. The mark per order keeps the same
  fill from counting twice. What the order reconciler reads in the broker's
  order book is told to the book too, under the same leg as the strategy's other
  orders. The web's subscriber takes only complete
  and partly filled orders.
- **A workflow's Close Positions node with a symbol** closes that symbol only,
  since 1.0.5, and now ends the legs of every strategy in it, in Live and in
  the sandbox. The web squares off the whole account in Live and names no
  order, so its book keeps those legs.
- **Close All in Live names no orders**, because the brokers' answers do not,
  so it ends no leg by itself, as on the web. An intraday leg ends with the
  day; any other stays with its strategy. The position is then closed at the
  broker, and the page goes on showing the strategy's name beside it, not "Not
  confirmed". A workflow that sells what it holds could sell it again, so both
  guides tell the trader to stop or check such workflows.
- **The mode is read once** and passed down to the order, where the web pins
  the sandbox for the length of the call.
- **Old records are sorted in the background after the first start**, not by
  a command. If the logs or the sandbox cannot be read, nothing is sorted and
  the next start tries again; the web sorts what it can. Until then every old
  record counts in both modes, as before.
- **The question about old records covers closed ones** with a profit or loss
  too. The web has a command in its upgrade folder for those, and names it in
  the log line of Strategy P&L; here the line names the Positions page.
- **Brokers without order updates** (Delta Exchange, CoinDCX and thirteen
  others, the same as on the web: `docs/port/feed-parity-matrix.md`). Only the
  Positions page asks the order book what became of their orders. A workflow
  never does: in Live its Strategy P&L counts no fill of theirs, so an exit built
  on it does not fire. As on the web; the guides say so.
- **A closed leg that is still asked about counts as a holder.** The question
  about old records covers closed ones here (above), so a page or a strategy
  beside one is not taken to have had the position alone, and its share does not
  borrow the broker's figures. The web leaves such a leg out of its answer.
- **A triggered GTT announces its order as one value.** The web sends the
  order's strategy and product as fields of `gtt.triggered`; here they are one
  value, `TriggeredOrder`, present only when the sandbox placed an order. What
  the page and the alerts receive did not change.
- **Agent routines** have no name of their own here; they come with the Agent.
- **The page keeps the rows last read** when a refresh fails, with a note, and
  only the latest request counts, as on the desktop's other book pages. The
  messages for orders still resting behind a stop stay.
- **A close from the terminal names its mode too.** Close and Close all in the
  dock, and Close position and Reverse position in the chart's menu, send the
  mode the terminal shows and are refused in the other one, as on the Positions
  page. A question that is open when the mode changes is taken back, and an open
  chart menu closes. On the web
  they name none and act in the mode OpenAlgo is in. Close half and the close
  button on the chart's position line are orders like any other, here as on the
  web.
- **Two order names mean something here when an API caller sends them.** An
  order with the strategy name "Scalping exit" is no strategy's trade: Positions
  shows it as Manual and no Strategy P&L counts it, because the scalping
  terminal gives that name to the orders that close a whole position. A smart
  order named "UI Exit Position" with a quantity and a target of 0 counts as a
  trade of the Positions page, where the web takes it for its Close button and
  ends every holder's share.
- A desktop has one trader, so the web's filter by owner is left out.

## For OpenAlgo web

- In Live a workflow's Close Positions node calls the close of the whole
  account and ends no leg in the book (`services/close_position_service.py`
  publishes `position.closed` without an order). Strategy P&L goes on counting
  positions that are gone, until the day ends or the strategy trades again.
- `subscribers/strategy_book_subscriber.py` books an order only when its status
  is complete or partial. An exit for 10 that fills 4 and is then cancelled
  leaves 10 in the book and 6 at the broker: Positions shows the strategy with 10
  and Manual with -4, and a workflow's next exit can sell 10. Take the filled
  quantity of a cancelled, rejected or open order as well; the mark per order
  already keeps it from counting twice. Use only the broker's average price
  there, never the order's own price: for some brokers (Paytm) the filled
  quantity is worked out as quantity less remaining, so a cancelled order that
  filled nothing can read as filled in full.
- Close and Close All say nothing of a strategy or OpenScript run that still
  holds the position and will send its own exit later.

## The web's checks

Before the merge, at `7ac002ca3`, twelve checks failed; the logs of seven of
them were read, one or more of each kind. None shows a fault in the code carried: seven tests of
`test_broker_keys.py` could not import a stubbed module, one sandbox charges
test ran without the book's tables (they always exist here), one test guards
the web's own list of test files, and the lint job asked for `<output>` in two
components and for a renamed test helper (carried with `a94bf1f8a`). The run
on `a94bf1f8a` was cancelled before it finished; its one real failure was a
timing limit of a feed socket test on Windows.
