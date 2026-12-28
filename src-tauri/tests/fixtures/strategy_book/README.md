# What OpenAlgo web's strategy book did

One history a line. `src/services/position_strategies_service/tests/replay.rs` plays each through the desktop's
strategy book and its Positions answer, and compares every answer and the rows that are left.

| File | What it holds |
|---|---|
| `web_tests.jsonl` | 312 histories: every call that the web's own tests made to its book (`test/test_strategy_book_modes.py`, `test/test_strategy_book_leg_ends.py`, `test/test_position_strategies.py`), with what it answered |
| `histories.jsonl` | 40 random order histories: orders, fills in part and out of order, closes, settled legs and sandbox resets, on two contracts and in both modes, by two strategies and by OpenAlgo's own pages |
| `newest_orders.json` | the first 1,200 throws of the dice in the web's `test_the_newest_orders_name_the_pages_that_bought_what_is_held_or_nobody`: the orders placed (page, signed quantity) and the pages the web named, or `null` where it said that the orders do not tell. Played by `tests/pages.rs` beside the replay |

Recorded on 28 December 2026 from the web at commit `522b777f5` (openalgo#2972 as merged) by calling its own `database/strategy_book_db.py`,
`database/strategy_book_undecided.py` and `services/position_strategies_service.py`, unchanged, with a stand-in for the
broker's books. No order, account or key of a person is in them: the users are the tests' own names.

A history is `{name, steps, ends}`. A step has the moment (`at`, IST), the session's end when it is not 03:00 (`expiry`),
the rows the test itself had written before it (`set`), the call (`do` and its arguments), for the Positions answer what
the broker said (`broker`: its order book, its positions when they were asked for, whether its order feed was up), and the
answer (`gives`). `ends` holds the tables after the last step.

A holder's name is compared too, except that of an OpenScript run or an Agent routine: those are saved outside the
book, and a history has neither store.

Of `test_a_strategys_figures_are_those_of_the_strategy_pnl_node`, which asks after each of its 60 orders, every sixth answer
is kept.

Left out of the web's tests: the five about a second user of one installation, which the desktop does not have
(`test_settling_covers_the_users_legs_and_those_without_an_owner`,
`test_the_open_book_holds_one_users_open_legs_and_unfilled_orders_in_one_mode`,
`test_a_close_leaves_other_contracts_products_users_and_the_other_mode_alone`,
`test_the_trader_settles_their_own_positions_only`, `test_only_the_signed_in_traders_legs_are_shown`), eight of the
ten sizes of `test_an_upgrade_changes_no_figure_and_neither_does_settling`, and
`test_a_close_and_its_fill_arriving_together_end_the_leg`, whose close comes from a second thread and is not in the
recording (here: `a_fill_that_comes_before_its_close_ends_the_leg_once_the_close_is_known`).
