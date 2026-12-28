# OpenAlgo web pull request 2972: positions by strategy (1.0.16)

Ported from the open pull request marketcalls/openalgo#2972 at `7ac002ca3`,
plus its one later commit `a94bf1f8a` (page lint and test setup only, no
figure and no rule changed), on top of web `08a402652`. **The pull request is
not merged.** Compare its final version with ours before the release round;
the line in [README.md](README.md) stays where it is, and the next sync finds
the merged commits after it as usual.

## Newer on the web, not carried yet

On 28 December the pull request went on to `4126f19f4` (13:25 IST) and was
still being changed. These six commits are to be carried before the release
round, once they have settled:

| Web commit | What it changes |
| --- | --- |
| `ae2335528` | An order from Charts, Scalping, Option Chain, Holdings, GTT, Calendar Arbitrage or Positions goes by that page's name; "Manual" is only what no order of OpenAlgo explains, and an order without a strategy name is OpenAlgo's own. The order of a triggered sandbox GTT belongs to whoever placed the GTT |
| `a82873427` | OpenAlgo's own pages count as one holder |
| `25c6cfd5d` | A share shows an average price and P&L only when they are known to be true, otherwise the reason |
| `cfe43b119` | The pages' own average and P&L beside a strategy |
| `7a87e59d9`, `4126f19f4` | Two strategies of one name on one contract carry their ids, so Close asks |

They change `position_strategies_service.py`, `strategy_book_db.py` (filled
orders of the pages, closed legs), the subscriber, `sandbox/gtt_manager.py`,
`lib/positionStrategies.ts`, `usePositionRows.ts` and the Positions page. The
recorded histories have to be made again then, because the answer gains
`newest`, `alone` and `own_figures`. No rule for a Close or for Live and
Sandbox changes.

## What came over

| Web | Desktop |
| --- | --- |
| Positions page: Strategy column, group, filter, shares, the question before Close, the question about old records (`frontend/src/pages/Positions.tsx`, `components/books-a`, `lib/positionStrategies.ts`) | The same files under `src/` |
| `GET /positions/strategies`, `POST /positions/strategies/undecided`, `mode` on `/close_position` and `/close_all_positions` (`blueprints/orders.py`) | `src-tauri/src/server/routes/orders.rs`, `services/ui_order_service.rs` |
| `services/position_strategies_service.py` | `src-tauri/src/services/position_strategies_service.rs` and its folder |
| `database/strategy_book_db.py`, `strategy_book_migration.py`, `strategy_book_undecided.py`, `subscribers/strategy_book_subscriber.py` | `src-tauri/src/strategy/book/` |
| `upgrade/migrate_strategy_book_modes.py` | Migration `111_strategy_book_modes`, and `strategy/book/sorting.rs` once after the start |
| Strategy P&L node: one mode, `mode` and `undecided_legs` in its answer | `src-tauri/src/flow/nodes/books.rs` |
| A sandbox reset clears the sandbox book; an order update that carries one fill only | `sandbox/`, `events/mod.rs` |
| `services/openscript_books.py` | Nothing to do: a run's totals here come from the run's own fills, which are of one mode |

The API under `/api/v1` and the WebSocket did not change here. On the web one
answer gains a field, see below.

## The faults the desktop had too

Seen failing on the code of 1.0.15 (`flow/nodes/data_tests/strategy_modes.rs`):

1. A workflow tried in the sandbox and then run in Live read both trades as
   one position, so an exit built on its Strategy P&L acted on sandbox shares.
2. After Close on the Positions page the strategy still read its position as
   open, in Live and in the sandbox.
3. Close and Close All acted in whichever mode OpenAlgo was in, not the one
   the page showed.

## The figures are the web's

- Every call that the web's own tests make on the strategy book, 258
  histories with the answers the web gave, is replayed on ours, and so are 40
  random order histories (`src-tauri/tests/fixtures/strategy_book/`).
- The Strategy P&L goldens were recorded again from the web's node at
  `7ac002ca3`.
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
  book.
- **A workflow's Close Positions node with a symbol** closes that symbol only,
  since 1.0.5, and now ends the legs of every strategy in it, in Live and in
  the sandbox. The web squares off the whole account in Live and names no
  order, so its book keeps those legs.
- **Close All in Live names no orders**, because the brokers' answers do not,
  so it ends no leg by itself, as on the web. The position then shows as not
  confirmed.
- **The mode is read once** and passed down to the order, where the web pins
  the sandbox for the length of the call.
- **Old records are sorted in the background after the first start**, not by
  a command. If the logs or the sandbox cannot be read, nothing is sorted and
  the next start tries again; the web sorts what it can. Until then every old
  record counts in both modes, as before.
- **The question about old records covers closed ones** with a profit or loss
  too. The web has a command in its upgrade folder for those, and names it in
  the log line of Strategy P&L; here the line names the Positions page.
- **Crypto brokers** send the desktop no order updates, so their fills are
  settled from the order book when the page or a workflow asks.
- **The page keeps the rows last read** when a refresh fails, with a note, and
  only the latest request counts, as on the desktop's other book pages. The
  messages for orders still resting behind a stop stay.
- **The chart's own Close** sends no mode, on the web too. It acts in the mode
  OpenAlgo is in, which the chart shows.
- **Not carried: `mode` in each row of a split options order.** The web adds it
  to the `/api/v1/optionsorder` answer (its documentation does not say so),
  because it reads the mode again for every part. The desktop reads it once
  for the whole order. When the pull request is merged and the fixture
  `optionsorder/atm_ce_buy_with_splitsize` is recorded again, add the field.
- A desktop has one trader, so the web's filter by owner is left out.

## For OpenAlgo web

- In Live a workflow's Close Positions node calls the close of the whole
  account and ends no leg in the book (`services/close_position_service.py`
  publishes `position.closed` without an order). Strategy P&L goes on counting
  positions that are gone, until the day ends or the strategy trades again.

## The web's checks

At `7ac002ca3` twelve checks failed; the logs of seven of them were read, one
or more of each kind. None shows a fault in the code carried: seven tests of
`test_broker_keys.py` could not import a stubbed module, one sandbox charges
test ran without the book's tables (they always exist here), one test guards
the web's own list of test files, and the lint job asked for `<output>` in two
components and for a renamed test helper (carried with `a94bf1f8a`). The run
on `a94bf1f8a` was cancelled before it finished; its one real failure was a
timing limit of a feed socket test on Windows.
