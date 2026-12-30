Feature: Books, funds, margin and P&L
  The trader and the API clients see what the broker, or sandbox mode, says is
  there. What could not be read is said to be unread, never shown as nothing.

  Background:
    Given a trader signed in to OpenAlgo with a broker connected

  # -------------------------------------------------- which account is read

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/tests/it/webui2.rs "dashboard_funds"
  @FR-ACC-01 @FR-ACC-07
  Scenario: The mode decides whose money is shown
    Given the broker reports 125,000.50 of available cash
    When the Dashboard is opened in Live mode
    Then it shows 125,000.50
    When the trader switches to analyzer mode
    Then it shows the sandbox balance of 1,00,00,000

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "an_unreadable_analyzer_mode_refuses_orders_and_sends_nothing_live"
  @FR-ACC-01
  Scenario: The mode cannot be read
    Given the saved analyzer mode cannot be read
    When a client asks for its positions
    Then the request is refused
    And the broker's positions are not shown in place of the sandbox's

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/src/brokers/groww/tests.rs "unreadable_cash_order_book_is_an_error"
  # Test: src-tauri/src/brokers/groww/tests.rs "trade_book_reports_unread_fills_instead_of_inventing_them"
  # Test: src-tauri/tests/it/webui2.rs "dashboard_funds"
  @FR-ACC-02
  Scenario: A book that did not arrive is not an empty book
    Given the broker answers a request for the order book with a failure
    When a client asks for the order book
    Then the answer is an error with the broker's reason
    And it is not a success with no orders

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/tests/it/broker_unread_routes.rs "motilal_unknown_positions_are_never_flat_through_the_routes"
  # Test: src-tauri/tests/it/broker_coindcx.rs "an_unreadable_size_is_an_error_not_flat"
  @FR-ACC-02
  Scenario: A position whose size cannot be read is not closed
    Given the broker sends a position without a readable size
    When an order is sized from the position
    Then the request is refused
    And the position is not taken as closed

  # ---------------------------------------------------------------- books

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/src/services/account_service.rs "live_order_rows_match_the_web_transform"
  @FR-ACC-03
  Scenario: The order book counts its orders
    Given an open BUY, a completed SELL and a rejected SELL
    When a client asks for the order book
    Then it lists three orders
    And the counts are 1 buy, 2 sell, 1 completed, 1 open and 1 rejected

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/src/services/account_service.rs "a_traded_price_averages_the_rows_only_when_they_are_the_fills"
  @FR-ACC-04
  Scenario: An order filled in two parts
    Given an order for 10 filled 4 at 100 and 6 at 101
    When a client asks for the order's status
    Then the average price is 100.60

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/tests/it/broker_contract.rs "default_open_position_matches_symbol_exchange_product"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_books_report_exact_crypto_sizes_like_the_web"
  @FR-ACC-05
  Scenario Outline: How much is open
    Given 5 SBIN are held in MIS and 2 TCS are sold short in MIS on NSE
    When a client asks for the open position in <symbol> under <product>
    Then the quantity is <quantity>

    Examples:
      | symbol | product | quantity |
      | SBIN   | MIS     | 5        |
      | SBIN   | CNC     | 0        |
      | TCS    | MIS     | -2       |

  # Source: src-tauri/src/brokers/types.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "holdings_statistics_use_the_brokers_own_totals"
  @FR-ACC-06
  Scenario: The broker's totals of the holdings are kept
    Given a broker that reports its own totals, such as Angel One
    When a client asks for the holdings
    Then the totals are the broker's
    But for a broker that reports none they are worked out from the rows

  # Source: src-tauri/src/services/account_service.rs
  # Test: src-tauri/src/services/account_service.rs "live_funds_are_two_decimal_strings"
  @FR-ACC-07
  Scenario: The five figures of the funds
    When a client asks for the funds
    Then the answer has the available cash, collateral, realized P&L, unrealized P&L and margin in use

  # ---------------------------------------------------- margin and charges

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/src/services/market_data_service.rs "margin_refuses_an_unknown_leg_by_name"
  @FR-ACC-08
  Scenario: The margin always covers every order asked about
    Given two orders, the second with a symbol that does not exist
    When a client asks for their margin
    Then the request is refused and names the second order's symbol
    And no margin of the first order alone is given

  # Source: src-tauri/src/services/market_data_service.rs
  # Test: src-tauri/src/services/market_data_service.rs "margin_without_a_web_module_is_not_supported"
  @FR-ACC-08
  Scenario Outline: A broker without a margin calculation
    Given the trader is logged in to <broker>
    When a client asks for a margin
    Then the answer is 404, saying it is not supported for that broker

    Examples:
      | broker          |
      | HDFC Securities |
      | Nuvama          |
      | Rupeezy         |

  # Source: src-tauri/src/services/charges_service.rs
  # Test: src-tauri/tests/it/webui2.rs "api_v1_charges_answers_as_the_web"
  # Test: src-tauri/tests/it/webui2.rs "api_v1_charges_needs_no_broker_session"
  @FR-ACC-09
  Scenario: The charges of a delivery buy
    Given the brokerage plan as it comes
    When a client asks for the charges of buying 50 SBIN at 2,500 in CNC on NSE
    Then the total is 172.28
    And brokerage is 20.00, STT 125.00, stamp duty 19.00 and GST 4.31
    And the answer is the same in Live and in analyzer mode, with or without a broker

  # ---------------------------------------------------------------- pages

  # Source: src/hooks/useOrderEventRefresh.ts
  # Test: src/hooks/useOrderEventRefresh.test.tsx "refreshes when the broker reports a resting order filled (order_update)"
  # Test: src/hooks/useOrderEventRefresh.test.tsx "collapses a burst of events into one refresh"
  # Test: src/hooks/useOrderEventRefresh.test.tsx "refreshes once the connection comes back, and not when told not to"
  @FR-ACC-10
  Scenario: The books keep up without a click
    Given the Order Book page is open
    When a resting order fills at the broker
    Then the page reads the book again
    And five updates in one moment make one refresh
    And after a lost connection the page reads the book once more

  # Source: src/hooks/useLivePrice.ts
  # Test: src/hooks/useLivePrice.test.tsx "takes live prices for an open position"
  # Test: src/hooks/useLivePrice.test.tsx "keeps the REST values for a position that has been closed"
  @FR-ACC-11
  Scenario: Prices move only where a position is open
    Given an open position and one squared off today, in the same symbol
    When a new price arrives
    Then the open position shows the new price
    And the squared-off one keeps its figures

  # Source: src/pages/OrderBook.tsx
  # Test: src/pages/OrderBook.actions.test.tsx "offers Cancel and Modify on working orders only"
  # Test: src/pages/OrderBook.test.tsx "offers Cancel and Modify on an SL-M order waiting for its trigger"
  @FR-ACC-12
  Scenario: Buttons only where they can work
    Given an open LIMIT order, a stop order waiting for its trigger and a completed order
    Then the first two have Cancel and Modify
    And the completed order has neither

  # Source: src/pages/Positions.tsx
  # Test: src/pages/Positions.test.tsx "THE DEFECT: offers no Close on a position already squared off"
  # Test: src/pages/Positions.test.tsx "keeps the closed row and its realised P&L visible"
  # Test: src/pages/Positions.test.tsx "disables Close All when every position is squared off"
  @FR-ACC-13
  Scenario: A squared-off position
    Given every position of the day is squared off
    When the trader opens Positions
    Then the rows are still listed with their P&L
    And there is no Close on them and Close All cannot be pressed

  # Source: src/pages/OrderBook.tsx
  # Test: src/pages/OrderBook.actions.test.tsx "asks before cancelling all orders, and Keep Orders sends nothing"
  @FR-ACC-14
  Scenario: Cancel All is confirmed first
    Given two working orders
    When the trader presses Cancel All and then Keep Orders
    Then nothing is cancelled

  # Source: src/pages/OrderBook.tsx
  # Source: src/pages/TradeBook.tsx
  # Test: src/pages/OrderBook.actions.test.tsx "says so when the order book cannot be loaded"
  # Test: src/pages/TradeBook.test.tsx "says so when the trade book cannot be loaded"
  @FR-ACC-15
  Scenario Outline: A page whose book cannot be read
    Given the <book> cannot be read
    When the trader opens its page
    Then it says "<message>" where the table would be
    And it does not say that there are none

    Examples:
      | book       | message                |
      | order book | Failed to fetch orders |
      | trade book | Failed to fetch trades |

  # Source: src/pages/Positions.tsx
  # Source: src/pages/Holdings.tsx
  # Test: none
  @FR-ACC-15 @no-automated-test
  Scenario Outline: Positions and holdings that cannot be read
    Given the <book> cannot be read
    When the trader opens the page
    Then it says "<message>" where the table would be

    Examples:
      | book      | message                   |
      | positions | Failed to fetch positions |
      | holdings  | Failed to fetch holdings  |

  # Source: src/hooks/useBookRead.ts
  # Test: src/pages/bookReads.test.tsx "never keeps one mode's rows as the other's"
  # Test: src/pages/bookReads.test.tsx "drops an answer that was on its way when the mode changed"
  @FR-ACC-20
  Scenario: A book after a switch between Live and analyzer mode
    Given a book shows the rows of one mode
    When the trader switches to the other mode and the new book cannot be read
    Then the page says why, and none of the earlier rows is left

  # Source: src/pages/Dashboard.tsx
  # Source: src/pages/PnLTracker.tsx
  # Test: src/pages/Dashboard.test.tsx "reads -- when the new mode's funds cannot be read"
  # Test: src/pages/PnLTracker.test.tsx "clears the figures and the curve, and keeps them clear when the new mode's read fails"
  @FR-ACC-20
  Scenario Outline: Money after a switch between Live and analyzer mode
    Given the <page> shows the figures of Live mode
    When the trader switches to analyzer mode and its figures cannot be read
    Then every figure reads --
    And no figure of Live mode is left on the page

    Examples:
      | page        |
      | Dashboard   |
      | PnL Tracker |

  # ---------------------------------------------------------- P&L Tracker

  # Source: src-tauri/src/services/pnl_tracker_service.rs
  # Test: src-tauri/src/services/pnl_tracker_service.rs "round_trip_mtm_then_realized"
  # Test: src-tauri/tests/it/webui2.rs "pnl_tracker_shapes"
  @FR-ACC-16
  Scenario: A trade opened and closed in the morning
    Given 10 SBIN bought at 100 at 09:17 IST and sold at 103 at 09:20 IST
    When the trader opens PnL Tracker at 09:25 IST
    Then the line is at 0 from 09:15 IST until the first trade
    And it follows the price while the position was open
    And it stays at 30 after the sale

  # Source: src-tauri/src/services/pnl_tracker_service.rs
  # Source: src/components/desktop/PnlLeftOutNote.tsx
  # Test: src-tauri/tests/it/webui2.rs "pnl_tracker_says_what_it_could_not_read"
  # Test: src-tauri/src/services/pnl_tracker_service.rs "a_contract_without_candles_is_named"
  # Test: src/pages/PnLTracker.test.tsx "says in the report itself what the figures leave out, until a read is complete"
  @FR-ACC-16
  Scenario Outline: The figures leave something out
    Given <missing> cannot be read
    When the trader opens PnL Tracker
    Then the page says that <missing> is missing from the figures
    And the rest of the day is still drawn

    Examples:
      | missing                         |
      | the position book               |
      | the candles of one traded stock |

  # Source: src-tauri/src/services/pnl_tracker_service.rs
  # Test: src-tauri/src/services/pnl_tracker_service.rs "a_carried_position_and_an_intraday_trip_are_two_positions"
  # Test: src-tauri/src/services/pnl_tracker_service.rs "a_converted_position_is_drawn_once"
  @FR-ACC-17
  Scenario: Nothing is counted twice or left out
    Given a carried NRML position worth 55 today
    And an MIS trade in the same contract that made 30
    When the trader opens PnL Tracker
    Then the day's P&L is 85
    And a position converted from MIS to CNC is counted once

  # Source: src-tauri/src/services/pnl_capital.rs
  # Test: src-tauri/tests/it/webui2.rs "pnl_tracker_sends_the_capital_its_percentage_is_read_against"
  @FR-ACC-18
  Scenario: What the percentage is read against
    Given the account has 1,25,000.50 available and 2,500.25 in use
    When the trader opens PnL Tracker in Live mode
    Then the percentage is of 1,27,500.75
    And in analyzer mode it is of the sandbox capital
    But when the funds cannot be read, the chart is shown without a percentage

  # ---------------------------------------------------- positions by strategy

  # Source: src-tauri/src/services/position_strategies_service.rs
  # Source: src/lib/positionStrategies.ts
  # Test: src/pages/Positions.strategies.test.tsx "names who holds each position and leaves the figures of the broker alone"
  # Test: src-tauri/src/services/position_strategies_service/tests/replay.rs "every_call_of_the_webs_own_tests_answers_the_same"
  @FR-ACC-21
  Scenario: A position shared by a strategy and the trader
    Given the strategy "EMA Cross" bought 100 SBIN
    And the trader bought 50 SBIN from Charts in the same product
    When the trader opens Positions
    Then SBIN is one row of 150 with the tag "EMA Cross + Charts"
    And grouped by strategy it is one row of 100 and one of 50

  # Source: src-tauri/src/services/position_strategies_service/pages.rs
  # Test: src-tauri/src/services/position_strategies_service/tests/pages.rs "the_newest_orders_name_the_pages_that_bought_what_is_held_or_nobody"
  # Test: src-tauri/src/server/tests/position_strategies/pages.rs "an_order_from_one_of_openalgos_pages_is_named_after_the_page"
  @FR-ACC-21
  Scenario: The trader buys from one page and sells from another
    Given the trader bought 100 SBIN from Charts
    When the trader sells 40 of them from Scalping
    Then Positions shows 60 SBIN under "Charts"
    And Close on it is sent at once, because the trader is its only holder

  # Source: src-tauri/src/services/position_strategies_service/pages.rs
  # Test: src-tauri/src/server/tests/position_strategies/pages.rs "what_the_pages_closed_on_an_earlier_day_is_not_in_todays_answer"
  # Test: src/components/books-a/earlierDayProfit.test.ts "is not shown beside what a strategy bought today"
  @FR-ACC-21
  Scenario: A profit of an earlier day is not shown as today's
    Given the trader closed a NIFTY future yesterday with a profit of 750
    When a strategy buys the same contract today and the trader groups by strategy
    Then only the strategy's row is there, with its own P&L
    And the 750 is in no row and in no total

  # Source: src-tauri/src/services/position_strategies_service.rs
  # Test: src-tauri/src/server/tests/position_strategies.rs "a_book_that_cannot_be_read_is_an_error_and_not_an_empty_answer"
  # Test: src/pages/Positions.strategies.test.tsx "keeps the positions after %s, with one line and the missing sign"
  @FR-ACC-21
  Scenario: The strategies cannot be read
    When the trader opens Positions
    Then every position is there with its price and P&L, and "--" for its strategy
    And the page says that the strategies could not be read
    But it never says that no order of OpenAlgo explains them

  # Source: src/components/books-a/useCloseQuestion.ts
  # Test: src/pages/Positions.strategies.test.tsx "names the whole quantity and the holders before it closes anything"
  # Test: src/pages/Positions.strategies.test.tsx "closes at once what one strategy holds"
  @FR-ACC-22
  Scenario: Close on a shared position asks first
    Given SBIN is held by "EMA Cross" and by the trader
    When the trader presses Close on it
    Then a question names the mode, the whole quantity and both shares
    And nothing is sent until the trader confirms
    But Close on a position of one holder is sent at once, unless a running strategy holds it

  # Source: src-tauri/src/services/ui_order_service.rs
  # Test: src-tauri/src/server/tests/position_strategies.rs "a_close_pressed_in_the_other_mode_closes_nothing"
  # Test: src/pages/Positions.strategies.test.tsx "after %s, says so and shows the mode the server is in"
  @FR-ACC-23
  Scenario: OpenAlgo was switched to Live somewhere else
    Given the page shows the sandbox positions
    And OpenAlgo was switched to Live from a phone
    When the trader presses Close or confirms Close All
    Then no order is sent
    And the trader reads that OpenAlgo is in Live mode and nothing was closed
    And the page shows the Live positions

  # Source: src-tauri/src/strategy/book/mod.rs
  # Test: src-tauri/src/flow/nodes/data_tests/strategy_modes.rs "a_workflow_reads_only_the_mode_openalgo_is_in"
  @FR-ACC-24
  Scenario: A strategy goes from the sandbox to Live
    Given a workflow bought 100 SBIN in the sandbox
    When OpenAlgo is switched to Live and the workflow buys 10
    Then the workflow reads 10 held, not 110

  # Source: src-tauri/src/strategy/book/closes.rs
  # Test: src-tauri/src/strategy/book/tests.rs "a_close_ends_a_long_and_a_short_of_two_strategies_at_its_price"
  # Test: src-tauri/src/flow/nodes/data_tests/strategy_modes.rs "close_on_the_positions_page_ends_the_leg_in_the_sandbox"
  @FR-ACC-24
  Scenario: The trader closes what a strategy holds
    Given a workflow holds 100 SBIN
    When the trader presses Close on SBIN and it fills
    Then the workflow reads nothing held, and the profit at the price of the fill
    And its exit sells nothing a second time

  # Source: src-tauri/src/agent/tools/orders/plans.rs
  # Test: src-tauri/tests/it/agent_orders.rs "a_position_the_agent_closes_ends_the_workflows_share"
  # Test: src-tauri/tests/it/agent_orders.rs "an_agent_close_approved_in_the_action_center_ends_the_share_too"
  @FR-ACC-24
  Scenario: The Agent closes what a workflow holds
    Given a workflow holds 100 SBIN
    When the trader approves the Agent's close of SBIN and it fills
    Then the workflow reads nothing held
    But a smart order of an API client to 0 stays a trade of its own

  # Source: src-tauri/src/strategy/book/fills.rs
  # Test: src-tauri/src/strategy/book/subscriber/tests.rs "an_order_cut_short_is_booked_with_what_it_filled"
  # Test: src-tauri/src/strategy/book/subscriber/tests.rs "an_open_order_is_booked_as_it_fills_and_each_part_once"
  # Test: src-tauri/src/strategy/book/subscriber/tests.rs "an_order_that_ended_unfilled_books_nothing"
  @FR-ACC-24
  Scenario Outline: An order ends after a part of it filled
    Given a strategy's order for 10 SBIN of which 4 filled
    When the broker reports it as <status>
    Then the strategy holds 4, and telling it again adds nothing

    Examples:
      | status    |
      | cancelled |
      | rejected  |
      | open      |

  # Source: src-tauri/src/strategy/order_events/book.rs
  # Source: src-tauri/src/trading/runner/share.rs
  # Test: src-tauri/tests/it/strategy/book_told.rs "an_order_found_without_its_answer_is_the_strategys_in_the_book"
  # Test: src-tauri/tests/it/strategy/book_told.rs "an_entry_that_was_found_and_its_exit_are_one_leg"
  # Test: src-tauri/tests/it/strategy/book_told.rs "a_fill_the_order_book_shows_reaches_the_strategys_share_once"
  # Test: src-tauri/tests/it/trading_runner/book_told.rs "an_order_found_without_its_answer_is_the_runs_in_the_book"
  @FR-ACC-24
  Scenario: An order whose answer was lost is found in the broker's order book
    Given a running strategy sent an order and its answer was lost
    When OpenAlgo finds the order filled in the broker's order book
    Then Positions shows it under the strategy, once
    And not under "Manual"
    And the strategy's own exit ends that share, with the profit or loss of both orders

  # Source: src-tauri/src/strategy/book/subscriber.rs
  # Test: src-tauri/src/server/tests/position_strategies/pages.rs "the_order_of_a_triggered_sandbox_gtt_belongs_to_who_placed_the_gtt"
  # Test: src-tauri/src/strategy/book/subscriber/tests.rs "the_order_a_sandbox_gtt_placed_belongs_to_who_placed_the_gtt"
  @FR-ACC-24
  Scenario: A sandbox GTT triggers
    Given the strategy "Dip buyer" placed a GTT to buy 10 SBIN in the sandbox
    When it triggers and its order fills
    Then Positions shows the 10 SBIN under "Dip buyer"
    And its Strategy P&L counts them

  # Source: src-tauri/src/strategy/book/undecided.rs
  # Test: src-tauri/src/strategy/book/tests/upgrade.rs "an_undecided_leg_goes_on_in_each_mode_with_that_modes_trades"
  # Test: src-tauri/src/strategy/book/tests/upgrade.rs "a_leg_traded_in_both_modes_is_undecided_and_counts_in_both"
  @FR-ACC-25
  Scenario: A position from before the update that was traded in both modes
    Given a strategy held 100 SBIN when the app was updated
    When the strategy asks what it holds, in Live or in the sandbox
    Then it is 100, as before the update
    And Positions asks once whether it was Live or Sandbox

  # Source: src/components/books-a/ClosePositionDialog.tsx
  # Source: src/components/trading/RunningStrategies.tsx
  # Test: src/pages/Positions.running.test.tsx "asks first in %s, also with one holder, and names it"
  # Test: src/components/trading/dock/TradingDock.test.tsx "%s names the running strategy in %s"
  # Test: src/components/trading/ChartPane.actions.test.tsx "%s names a running strategy that holds the position in %s"
  @FR-ACC-26
  Scenario Outline: Close on what a running strategy holds
    Given the strategy "EMA Cross" runs in <mode> and holds 100 SBIN alone
    When the trader presses Close on SBIN <place>
    Then a question says that "EMA Cross" can still sell the same quantity again
    And it says to use Close leg or Stop on the page of "EMA Cross" instead
    And nothing is sent until the trader confirms

    Examples:
      | mode    | place                    |
      | Live    | on the Positions page    |
      | Sandbox | on the Positions page    |
      | Live    | in the dock under Charts |
      | Sandbox | in the menu of a chart   |

  # Source: src-tauri/src/trading/runner/held.rs
  # Test: src-tauri/tests/it/trading_runner/still_held.rs "a_running_script_is_named_while_it_holds_a_position"
  # Test: src/lib/trading/runningStrategies.test.ts "names every strategy once when all positions are closed"
  # Test: src/pages/Positions.running.test.tsx "names every running strategy that holds a position"
  @FR-ACC-26
  Scenario: Close All with a strategy and a script running
    Given "EMA Cross" and the OpenScript strategy "Breakout" each hold a position
    When the trader presses Close All
    Then the question names both, and where to close what each of them holds

  # Source: src-tauri/src/strategy/held.rs
  # Test: src-tauri/tests/it/strategy/still_held.rs "a_strategy_is_named_from_its_entry_until_it_is_flat"
  # Test: src-tauri/tests/it/strategy/still_held.rs "a_refused_entry_is_not_named"
  # Test: src-tauri/tests/it/strategy/still_held.rs "an_entry_without_an_answer_may_be_a_position"
  # Test: src-tauri/tests/it/trading_runner/still_held.rs "an_order_that_works_may_be_a_position"
  # Test: src-tauri/tests/it/strategy/still_held.rs "each_mode_names_its_own_runs"
  @FR-ACC-26
  Scenario Outline: When a strategy counts as holding a position
    Given a running strategy whose entry <state>
    Then Close on that position <does>

    Examples:
      | state                                 | does                                          |
      | works and has not been seen to fill   | asks first and says that it may hold it       |
      | has filled a first part               | asks first and names it                       |
      | was sent and has no answer yet        | asks first and says that it may hold it       |
      | was refused by the broker             | does not name it                              |
      | was closed by its own exit in full    | does not name it                              |
      | was made in the other mode            | does not name it                              |

  # Source: src/lib/trading/runningStrategies.ts
  # Source: src-tauri/src/services/running_positions.rs
  # Test: src/lib/trading/runningStrategies.test.ts "points to Stop alone while the entry has not filled completely"
  # Test: src/lib/trading/runningStrategies.test.ts "tells of an exit that is already on its way, and offers no second one"
  # Test: src/lib/trading/runningStrategies.test.ts "promises no stop-loss and no way out while an order has no answer"
  # Test: src/lib/trading/runningStrategies.test.ts "says the same of an OpenScript strategy, also of what it is known to hold"
  # Test: src/lib/trading/runningStrategies.test.ts "does not say that a script sends nothing while an order of it waits for approval"
  # Test: src-tauri/tests/it/trading_runner/still_held.rs "an_order_that_waits_for_approval_is_told_as_that"
  # Test: src-tauri/tests/it/trading_runner/still_held.rs "an_order_without_an_answer_may_be_a_position"
  @FR-ACC-26
  Scenario Outline: Close while an order of the strategy is not settled
    Given the strategy "EMA Cross" runs and its <order>
    When the trader presses Close on that position
    Then the question says <what>

    Examples:
      | order                          | what                                                                     |
      | entry has filled in part       | to press Stop, and that Close leg works only once the entry has filled   |
      | exit has been sent             | that both orders can fill, and to check that exit in the Order Book      |
      | entry has had no answer        | that no stop-loss is sent and that Close leg and Stop cannot close it    |
      | exit waits for approval        | that it can still be sent, and to approve or reject it before Stop       |

  # Source: src-tauri/src/strategy/held.rs
  # Test: src-tauri/tests/it/strategy/still_held.rs "a_run_that_could_not_be_read_back_is_named_for_its_own_contracts"
  # Test: src/lib/trading/runningStrategies.test.ts "does not advise against closing what nothing watches"
  @FR-ACC-26
  Scenario: Close on what a run holds that could not be read back
    Given a run of "EMA Cross" that sold a NIFTY option could not be read back after a restart
    When the trader presses Close on that option
    Then the question says that OpenAlgo does not watch it and sends nothing for it
    And it does not advise against the close
    And Close on any other position does not name "EMA Cross"

  # Source: src/components/books-a/useCloseQuestion.ts
  # Test: src/pages/Positions.running.test.tsx "leaves the open question as it is, and says afterwards what was not closed"
  # Test: src/pages/Positions.running.test.tsx "asks about it when it is pressed again"
  @FR-ACC-26
  Scenario: Close pressed on two positions at once
    Given running strategies hold SBIN and INFY
    When the trader presses Close on SBIN and at once on INFY
    Then the question about SBIN stays until it is answered
    And a message then says that INFY was not closed

  # Source: src/lib/trading/runningStrategies.ts
  # Test: src/pages/Positions.running.test.tsx "asks when that could not be read, and never closes without a word"
  # Test: src-tauri/tests/it/strategy/still_held.rs "runs_that_cannot_be_read_are_an_error"
  # Test: src-tauri/tests/it/strategy/still_held.rs "a_run_without_a_state_is_named"
  @FR-ACC-26
  Scenario: What the running strategies hold cannot be read
    When the trader presses Close on SBIN
    Then the question says that OpenAlgo could not read it, and what can happen
    And nothing is sent until the trader confirms

  # Source: src-tauri/src/services/running_positions.rs
  # Source: src/lib/positionStrategies.ts
  # Test: src/lib/trading/runningStrategies.test.ts "finds a carried position under either word for it, in Live"
  # Test: src/lib/trading/runningStrategies.test.ts "finds the one position of a broker that has no MIS on the exchange"
  # Test: src/pages/Positions.running.test.tsx "asks for a carried option whichever word the broker has for it"
  # Test: src/components/trading/dock/TradingDock.test.tsx "names the running strategy of a carried option that the broker shows as CNC"
  # Test: src/components/trading/ChartPane.actions.test.tsx "names the running strategy of a carried position that the broker shows as CNC"
  # Test: src/components/agent/OrderApproval.test.tsx "names it for a carried option asked for as %s"
  # Test: src-tauri/tests/it/scalping/one_product.rs "a_running_strategy_is_named_for_the_one_position"
  # Test: src-tauri/tests/it/scalping/carried.rs "a_running_strategy_is_named_by_its_own_position"
  @FR-ACC-27 @FR-ACC-26
  Scenario Outline: Close on a position the broker shows under another product
    Given the running strategy "EMA Cross" bought 65 of an NFO option as <sent> at <broker>
    And <broker> shows the position as <shown>
    When the trader presses Close on it
    Then the question names "EMA Cross" before anything is sent

    Examples:
      | broker        | sent | shown |
      | Nubra         | NRML | CNC   |
      | Motilal Oswal | MIS  | NRML  |

  # Source: src-tauri/src/strategy/book/products.rs
  # Test: src-tauri/tests/it/scalping/carried.rs "a_close_of_the_cnc_row_ends_what_a_workflow_bought_as_nrml"
  # Test: src-tauri/tests/it/scalping/one_product.rs "a_close_ends_what_a_workflow_bought_as_mis"
  # Test: src-tauri/tests/it/scalping/one_product.rs "what_a_workflow_bought_as_mis_is_held_the_next_day"
  # Test: src-tauri/tests/it/scalping/one_product.rs "a_share_from_before_the_update_ends_with_its_position"
  # Test: src-tauri/src/strategy/book/tests.rs "a_carried_derivative_is_one_position_under_either_word"
  # Test: src/lib/positionStrategies.test.ts "matches a carried derivative whichever word the broker has for it"
  @FR-ACC-27 @FR-ACC-24
  Scenario: A workflow's share of a position the broker shows under another product
    Given a workflow bought 65 of an NFO option as MIS at Motilal Oswal, which shows it as NRML
    Then Positions names the workflow for that position
    And the workflow reads 65 held, the next day too
    When the trader presses Close on the position and it fills
    Then the workflow reads nothing held

  # Source: src-tauri/src/services/order_strategies_service.rs
  # Source: src/pages/OrderBook.tsx
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "each_order_is_named_and_one_from_elsewhere_is_left_out"
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "one_order_number_in_live_and_in_sandbox_is_two_orders"
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "no_order_of_the_sandbox_is_left_without_a_name"
  # Test: src/pages/Books.strategies.test.tsx "names who sent each order and filters by nothing until asked to"
  @FR-ACC-28
  Scenario Outline: Who sent an order
    Given <sender> sent an order
    When the trader opens Order Book or Trade Book in the mode of that order
    Then its Strategy column reads "<name>"

    Examples:
      | sender                             | name      |
      | the strategy "EMA Cross"           | EMA Cross |
      | the trader, from Charts            | Charts    |
      | an API call without a name         | OpenAlgo  |
      | the trader, in the broker's app    | Manual    |

  # Source: src/pages/OrderBook.tsx
  # Source: src/pages/TradeBook.tsx
  # Test: src/pages/Books.strategies.test.tsx "shows the orders of the strategies chosen, and all of them once cleared"
  # Test: src/pages/Books.strategies.test.tsx "counts the orders of the strategies chosen, and those of the server without a choice"
  # Test: src/pages/Books.strategies.test.tsx "says that Cancel All reaches the orders a filter hides"
  # Test: src/pages/Books.strategies.test.tsx "writes the strategy as the last column of the export"
  @FR-ACC-28
  Scenario: Filter the order book by strategy
    Given open orders of "EMA Cross" and of Charts
    When the trader picks "EMA Cross" under Strategy in Filters
    Then only its orders are listed, counted and exported
    And the question of Cancel All says how many open orders the filters hide

  # Source: src-tauri/src/services/order_strategies_service.rs
  # Source: src/components/books-b/useOrderStrategies.ts
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "a_record_that_cannot_be_read_is_not_an_empty_one"
  # Test: src/pages/Books.strategies.test.tsx "keeps every order and says so when the strategies cannot be read"
  # Test: src/pages/Books.strategies.test.tsx "asks once more about a new order before it calls it Manual"
  @FR-ACC-28
  Scenario: The names of the orders cannot be read
    When the trader opens Order Book
    Then every order is there, with "--" for its strategy
    And the page says that the strategies could not be read
    But it never says that the orders are Manual

  # Source: src-tauri/src/services/order_strategies_service.rs
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "trades_that_carry_another_number_than_their_order_are_not_matched"
  # Test: src/pages/Books.strategies.test.tsx "does not call trades Manual that a broker lists under another number"
  @FR-ACC-28
  Scenario: Trades that carry another number than their order
    Given the trader is signed in to 5paisa in Live
    When the trader opens Trade Book
    Then its trades have "--" for their strategy, with the reason
    And the Order Book names the strategy of each order

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "the_orders_of_close_all_in_live_are_named_as_in_the_sandbox"
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "an_order_of_close_all_in_live_changes_nothing_a_strategy_holds"
  @FR-ACC-29
  Scenario: The orders of Close All in Live
    Given "EMA Cross" holds 10 SBIN in Live, among three open positions
    When the trader presses Close All
    Then each of the three orders reads "Square-off"
    And what "EMA Cross" holds in OpenAlgo's record is as before

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "close_all_names_its_own_orders_and_not_the_terminals"
  @FR-ACC-29 @FR-ACC-24
  Scenario: Close All with a scalping stop on one of two positions
    Given a workflow bought the position that has the scalping stop
    When the trader presses Close All in Live
    Then the order of that position reads "Scalping", and the workflow holds nothing once it fills
    And the order of the other position reads "Square-off"

  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "the_order_of_the_close_button_is_named_after_its_page"
  # Test: src-tauri/src/server/tests/position_strategies/orders.rs "an_order_that_closes_a_position_is_named_after_who_sent_it"
  @FR-ACC-29
  Scenario: The order of a Close
    When the trader presses Close on a position
    Then its order reads "Positions"
    But a position the Agent closes reads the Agent's name, and a scalping stop's order "Scalping"

  # -------------------------------------------------------------- exports

  # Source: src/lib/csvFileName.ts
  # Source: src/lib/utils.ts
  # Test: src/pages/bookReads.test.tsx "exports by the day in India, with a loss as a number"
  # Test: src/lib/utils.csv.test.ts "guards the text %j"
  @FR-ACC-19
  Scenario Outline: A book is saved as a CSV file
    Given the <page> page has rows
    When the trader presses Export
    Then a file named <file> with the date in India is saved
    And a loss is a number in it
    But a text that starts with =, +, - or @ gets a quote mark in front

    Examples:
      | page       | file      |
      | Order Book | orderbook |
      | Trade Book | tradebook |
      | Positions  | positions |
      | Holdings   | holdings  |
      | Positions  | positions |
      | Holdings   | holdings  |
