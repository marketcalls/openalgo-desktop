Feature: Sandbox mode
  With analyzer mode on, orders go to a simulated account that fills them from
  the broker's live prices. It behaves like an account at a broker, and nothing
  it does can reach the real one.

  Background:
    Given analyzer mode is on
    And a broker is connected for market data

  # -------------------------------------------- apart from the real account

  # Source: src-tauri/src/services/order_service.rs
  # Source: src-tauri/src/sandbox/orders.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "analyzer_mode_never_reaches_the_broker_and_publishes_analyze_events"
  # Test: src-tauri/tests/it/e2e_scripted_broker.rs "a_sandbox_order_from_the_option_chain_reaches_the_order_book_and_never_the_broker"
  @FR-SBX-01 @FR-SBX-02
  Scenario: An order from the Option Chain stays in the sandbox
    Given the NIFTY option chain is open on 19 October 2026
    When the trader buys one lot of the at-the-money call at MARKET in NRML
    Then the answer says mode "analyze"
    And its order id has 14 digits and starts with 261019
    And the order is complete in the order book
    And the broker was asked for prices and received no order

  # Source: src-tauri/src/sandbox/engine.rs
  # Test: src-tauri/tests/it/sandbox_engine.rs "analyzer_mode_on_catches_up_then_starts_and_off_stops"
  # Test: src-tauri/tests/it/api_v1_events.rs "analyzer_toggle_starts_and_stops_the_sandbox_engine"
  @FR-SBX-03
  Scenario: Switching the mode off and on again
    Given shares bought in CNC yesterday and analyzer mode off since
    When the trader turns analyzer mode on
    Then the shares are in the holdings
    And resting orders can fill
    When the trader turns analyzer mode off
    Then the sandbox stops filling orders

  # ---------------------------------------------------- capital and settings

  # Source: src-tauri/src/sandbox/config.rs
  # Test: src-tauri/src/sandbox/config.rs "twenty_two_keys_with_web_defaults"
  # Test: src-tauri/src/sandbox/config.rs "validation_messages_match_the_web"
  @FR-SBX-04
  Scenario: The starting capital
    Given a new sandbox account
    Then its capital is 1,00,00,000
    And the trader can change it to 5,00,000
    But not to 1,234

  # Source: src-tauri/src/sandbox/config.rs
  # Test: src-tauri/src/sandbox/config.rs "validation_messages_match_the_web"
  # Test: src-tauri/tests/it/webui2.rs "sandbox_settings_reset_and_pnl"
  @FR-SBX-05
  Scenario Outline: A setting outside its limits
    When the trader sets <setting> to <value>
    Then the change is refused with "<reason>"

    Examples:
      | setting                 | value | reason                       |
      | equity MIS leverage     | 51    | Leverage cannot exceed 50x   |
      | equity MIS leverage     | 0.5   | Leverage must be at least 1x |
      | the MCX square-off time | 2330  | Time must be in HH:MM format |
      | the MCX square-off time | 24:00 | Invalid time format          |

  # Source: src-tauri/src/sandbox/mod.rs
  # Test: src-tauri/tests/it/sandbox_engine.rs "a_reset_pauses_and_resumes_a_running_engine"
  # Test: src-tauri/tests/it/sandbox_charges.rs "resetting_the_sandbox_clears_the_charges_and_restores_the_plan"
  # Test: src-tauri/tests/it/webui2.rs "sandbox_settings_reset_and_pnl"
  @FR-SBX-06
  Scenario: Starting over
    Given the trader has traded in the sandbox and changed the MIS leverage and the brokerage plan
    When the trader resets the sandbox
    Then the order book, trades and positions are empty
    And the capital is 1,00,00,000 with no charges paid
    And the MIS leverage is 5x and the brokerage plan is the default one

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "the_weekly_reset_runs_on_the_configured_day"
  @FR-SBX-07
  Scenario: A weekly reset
    Given the weekly reset is set to Tuesday 09:15 IST
    And a CNC order is resting on Monday
    When Tuesday 09:15 IST comes
    Then the available balance is the starting capital
    And there are no holdings
    And the resting order is cancelled

  # ----------------------------------------------------------------- margin

  # Source: src-tauri/src/sandbox/funds.rs
  # Test: src-tauri/src/sandbox/funds.rs "test_leverage_calculations"
  @FR-SBX-08
  Scenario Outline: What an order blocks
    When the trader places <order>
    Then <margin> of the balance is blocked

    Examples:
      | order                                        | margin      |
      | a buy of 100 RELIANCE at 1,200 in MIS        | 24,000.00   |
      | a buy of 100 RELIANCE at 1,200 in CNC        | 1,20,000.00 |
      | a buy of 65 NIFTY futures at 22,500 in NRML  | 1,46,250.00 |
      | a sell of 65 NIFTY calls at 156.95 in NRML   | 10,201.75   |

  # Source: src-tauri/src/sandbox/funds.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "cancel_of_an_opening_mis_order_releases_its_reservation"
  # Test: src-tauri/tests/it/sandbox_concurrency.rs "test_two_cancels_of_one_order_release_its_margin_once"
  @FR-SBX-08
  Scenario: A cancelled order gives its margin back once
    Given a resting LIMIT buy in MIS that blocks margin
    When it is cancelled twice at the same moment
    Then the margin in use is 0
    And the available balance is what it was before the order

  # Source: src-tauri/src/sandbox/placement.rs
  # Test: src-tauri/tests/it/sandbox_place_atomic.rs "two_orders_for_the_last_funds_place_one_and_refuse_the_other"
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_insufficient_funds"
  @FR-SBX-09
  Scenario: Two orders for the last funds
    Given 1,00,00,000 is available
    When two orders that need 60,00,000 each arrive together
    Then one is placed
    And the other is refused with "Insufficient funds"
    And 60,00,000 is blocked

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "an_exit_that_would_open_a_position_without_funds_is_rejected_at_fill"
  # Test: src-tauri/tests/it/sandbox_fills.rs "an_exit_that_fills_after_the_position_is_flat_blocks_its_own_margin"
  @FR-SBX-10
  Scenario: A stop left behind after the target filled
    Given 2,000 SBIN were bought in MIS with a stop and a target
    And the target filled, so the position is closed
    And most of the balance is now used by another order
    When the price falls to the stop
    Then the stop is rejected with "Insufficient funds"
    And no short position is opened

  # Source: src-tauri/src/sandbox/funds.rs
  # Test: src-tauri/tests/it/sandbox_props.rs "netting_invariants_hold_through_any_fill_sequence"
  @FR-SBX-11 @FR-SBX-19
  Scenario: The account adds up after any series of trades
    Given charges are switched off
    When any mix of buys and sells in one symbol fills
    Then the margin in use is what the open position holds, and 0 when flat
    And the available balance plus margin less realized P&L is the starting capital

  # Source: src-tauri/src/sandbox/funds.rs
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "a_fill_elsewhere_leaves_a_resting_order_its_margin"
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "orders_gtts_and_positions_are_counted_together"
  @FR-SBX-11
  Scenario: A resting order keeps its margin when another order fills
    Given a LIMIT order in one symbol rests with its margin blocked
    When an order in another symbol fills
    Then the resting order's margin is still blocked
    And cancelling the resting order gives back exactly that margin

  # Source: src-tauri/src/sandbox/orders/modify.rs
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "a_modified_order_reserves_what_it_now_needs"
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "a_change_the_balance_cannot_cover_is_refused_whole"
  @FR-SBX-39
  Scenario: Changing an order moves its margin
    Given a resting LIMIT buy with its margin blocked
    When the trader doubles its quantity
    Then twice the margin is blocked
    When the trader asks for more than the balance can carry
    Then the change is refused with "Insufficient funds" and the order is unchanged

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "a_reversal_holds_the_margin_of_the_quantity_it_opens"
  @FR-SBX-40
  Scenario: A reversal holds the margin of what it opens
    Given a long MIS position of 100 shares
    When an order to sell 150 shares fills
    Then the short position of 50 shares holds the margin of 50 shares

  # ------------------------------------------------------------------ fills

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "market_order_fills_at_the_far_side_of_the_quote"
  @FR-SBX-12
  Scenario: A MARKET order pays the spread
    Given SBIN trades at 100 with a bid of 99.95 and an ask of 100.05
    When the trader buys 1 and sells 1 at MARKET
    Then the buy fills at 100.05
    And the sell fills at 99.95

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "fill_matrix_tick_path"
  # Test: src-tauri/tests/it/sandbox_fills.rs "fill_matrix_polling_path"
  @FR-SBX-13 @FR-SBX-14
  Scenario Outline: Where each kind of order fills
    Given SBIN trades at 100
    When the trader places a <type> <side> with price <price> and trigger <trigger>
    And the price then moves to <moves to>
    Then the order fills at <fill>

    Examples:
      | type  | side | price | trigger | moves to | fill  |
      | LIMIT | BUY  | 105   | none    | 100      | 100   |
      | LIMIT | BUY  | 95    | none    | 90       | 95    |
      | LIMIT | SELL | 105   | none    | 106      | 105   |
      | SL    | BUY  | 106   | 105     | 105.50   | 105.50 |
      | SL    | SELL | 94    | 95      | 94.50    | 94.50 |
      | SL-M  | BUY  | none  | 105     | 105      | 105   |
      | SL-M  | SELL | none  | 95      | 94       | 94    |

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "fill_matrix_tick_path"
  @FR-SBX-14
  Scenario: A stop whose limit is passed waits inside its limit
    Given a stop buy with trigger 105 and limit 106
    When the price jumps to 107
    Then the order is open and not filled
    When the price comes back to 105.50
    Then the order fills at 105.50

  # Source: src-tauri/src/sandbox/stop_triggers.rs
  # Test: src-tauri/tests/it/sandbox_triggered_stop_loss.rs "a_touch_is_recorded_with_the_status_it_opens"
  # Test: src-tauri/tests/it/sandbox_triggered_stop_loss.rs "a_touched_stop_stays_open_across_restarts"
  # Test: src-tauri/tests/it/sandbox_triggered_stop_loss.rs "a_triggered_stop_refuses_a_new_trigger"
  @FR-SBX-41
  Scenario: A stop whose trigger was touched is a limit order
    Given a stop buy whose trigger was touched at a price above its limit
    When the price falls below both the trigger and the limit
    Then the order fills at its limit, without a second touch
    And the same holds when the app was closed in between
    And while it was open its trigger price could not be changed

  # Source: src-tauri/src/sandbox/orders.rs
  # Test: src-tauri/tests/it/sandbox_margin_ledger.rs "an_order_resting_from_an_earlier_day_is_listed_and_cancelled_with_the_rest"
  @FR-SBX-42
  Scenario: An order from an earlier day is still in the order book
    Given a CNC LIMIT order placed on an earlier day is still open
    When the trader opens the order book
    Then the order is listed with the day it was placed
    And Cancel All cancels it and gives its margin back

  # Source: src-tauri/src/sandbox/execution.rs
  # Test: src-tauri/tests/it/sandbox_concurrency.rs "two_simultaneous_triggers_on_one_position_produce_exactly_one_fill"
  # Test: src-tauri/tests/it/sandbox_concurrency.rs "test_a_cancel_racing_a_fill_leaves_one_outcome"
  @FR-SBX-15
  Scenario: One order, one outcome
    Given a resting LIMIT buy for 10 SBIN
    When eight price updates that would fill it arrive together
    Then there is one trade for 10
    And when a cancel and a fill meet, the order is either cancelled with no trade or complete with one

  # Source: src-tauri/src/sandbox/quotes.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "a_tick_received_too_long_ago_is_not_filled_at"
  @FR-SBX-16
  Scenario: An old price fills nothing
    Given a resting LIMIT buy at 95
    When a price of 94 received 60 seconds ago is looked at
    Then the order stays open
    When a price of 94 arrives now
    Then the order fills

  # Source: src-tauri/src/sandbox/quotes.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "test_both_fill_paths_consult_the_guard"
  @FR-SBX-16
  Scenario: A price that contradicts its own day range
    Given the broker says RELIANCE last traded at 1,047.60 with a day's range of 1,262 to 1,345
    When the trader buys at MARKET
    Then the order waits
    When the broker's price is 1,296
    Then the order fills at 1,296

  # Source: src-tauri/src/sandbox/placement.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "a_market_order_with_no_price_anywhere_is_refused"
  # Test: src-tauri/tests/it/sandbox_fills.rs "a_market_order_without_a_quote_rests_on_the_last_position_price_and_fills_on_the_next_tick"
  @FR-SBX-17
  Scenario: A MARKET order without a price
    Given the broker gives no price for SBIN
    When the trader buys SBIN at MARKET with no position in it
    Then the order is refused, saying the current price could not be fetched
    But with a position in SBIN the order waits and fills at the next price

  # Source: src-tauri/src/sandbox/engine.rs
  # Test: src-tauri/tests/it/sandbox_engine.rs "a_fresh_symbol_does_not_hide_a_stalled_one"
  # Test: src-tauri/tests/it/sandbox_engine.rs "the_polling_fallback_runs_only_while_the_feed_is_stale"
  @FR-SBX-18
  Scenario: One symbol's prices stop while others keep coming
    Given resting orders in SBIN and TCS
    And TCS prices arrive while the SBIN feed is silent
    When SBIN trades through its order's limit
    Then the sandbox asks the broker for SBIN and the order fills
    And it subscribes to SBIN again, and leaves TCS alone

  # -------------------------------------------------------------- positions

  # Source: src-tauri/src/sandbox/positions.rs
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_scenario_4"
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_scenario_3_reversal_in_mis"
  @FR-SBX-19
  Scenario: Adding to a position and turning it round
    Given 100 ZEEL bought at 112.37 in CNC
    When 100 more are bought at 114.37
    Then the position is 200 at 113.37
    But when 200 are sold in MIS against 100 bought at 112.37 in MIS
    Then that position is 100 short at 112.37, with margin for 100

  # Source: src-tauri/src/sandbox/placement.rs
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_cnc_sell_exceeding_position"
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_rejected_order_appears_in_the_orderbook"
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "test_cnc_sell_with_holdings"
  @FR-SBX-20
  Scenario: Selling more shares than there are
    Given 50 RELIANCE bought today in CNC and none in the holdings
    When the trader sells 100 in CNC
    Then the order is rejected, saying only 50 shares are available
    And a rejected order is listed in the order book with its reason

  # Source: src-tauri/src/sandbox/positions.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "a_close_without_a_price_is_pending_and_repeat_closes_do_not_reverse"
  # Test: src-tauri/tests/it/sandbox_restart.rs "a_pending_close_survives_a_restart_and_is_not_placed_twice"
  @FR-SBX-21
  Scenario: Closing twice while there is no price
    Given 10 SBIN held in MIS and no price for SBIN
    When the trader closes all positions twice, with a restart in between
    Then each answer says 0 positions closed and 1 close order waiting for a price
    And one SELL of 10 is waiting
    When a price arrives
    Then the position is 0, not 10 short

  # ---------------------------------------------------------------- charges

  # Source: src-tauri/src/sandbox/charge_manager/mod.rs
  # Test: src-tauri/tests/it/sandbox_charges.rs "a_fill_records_its_charges_and_takes_them_from_the_balance"
  # Test: src-tauri/tests/it/sandbox_charges.rs "a_round_trip_keeps_pnl_gross_and_the_margin_books_balanced"
  @FR-SBX-22
  Scenario: What a delivery trade costs
    Given the default brokerage plan
    When 50 RELIANCE bought at 2,500 in CNC are sold at 2,600
    Then the buy paid 172.28 and the sell 158.46
    And the realized P&L is 5,000
    And the available balance grew by 5,000 less the charges

  # Source: src-tauri/src/sandbox/charge_manager/settings.rs
  # Test: src-tauri/tests/it/sandbox_charges.rs "a_saved_plan_applies_from_the_next_fill"
  # Test: src-tauri/tests/it/sandbox_charges.rs "with_charges_off_a_fill_leaves_the_figures_it_always_left"
  @FR-SBX-23
  Scenario: A new brokerage plan is not backdated
    Given a delivery buy that paid 20 of brokerage
    When the trader saves 0.5% for delivery and buys 50 at 2,500 again
    Then the second buy pays 625 of brokerage
    And the first still shows 20
    And with charges switched off the next trade pays nothing

  # Source: src-tauri/src/sandbox/charges/mod.rs
  # Test: src-tauri/tests/it/sandbox_charges.rs "the_calculator_reproduces_the_reference_intraday_trade"
  # Test: src-tauri/src/sandbox/charges/tests.rs "a_round_trip_shows_the_lines_the_published_calculator_shows"
  @FR-SBX-24
  Scenario: The Brokerage Calculator
    Given a plan of 20 an order or 0.03%, whichever is lower
    When the trader prices 400 shares bought at 1,000 and sold at 1,100 intraday on NSE
    Then the charges are 200.62
    And the net P&L is 39,799.38
    And the trade breaks even after 0.50 points

  # ------------------------------------- square-off, settlement and the day

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "square_off_at_1515_cancels_resting_mis_orders_then_closes_mis_positions"
  # Test: src-tauri/tests/it/sandbox_concurrency.rs "test_the_primary_and_backup_sweeps_close_a_position_once"
  @FR-SBX-25
  Scenario: The 15:15 square-off
    Given an open MIS position and a resting MIS order in SBIN on NSE
    And a resting CNC order in SBIN
    And an open MIS position in crude oil on MCX
    When it is 15:15 IST
    Then the SBIN position is closed with one order and the MIS order is cancelled
    And the CNC order is still open
    And the crude oil position is closed at 23:30 IST

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "a_square_off_without_a_price_rests_once_and_fills_when_prices_return"
  @FR-SBX-21 @FR-SBX-25
  Scenario: The square-off finds no price
    Given an open MIS position in SBIN and no price for it at 15:15 IST
    When the square-off runs again at 15:16 and 15:17 IST
    Then one close is waiting
    And it fills when a price arrives

  # Source: src-tauri/src/sandbox/placement.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "mis_orders_are_refused_after_the_exchange_square_off_time"
  @FR-SBX-26
  Scenario Outline: When a new MIS order is accepted
    When a MIS order for <exchange> arrives at <time> IST
    Then it is <answer>

    Examples:
      | exchange | time              | answer   |
      | NSE      | 15:14:59          | accepted |
      | NSE      | 15:15             | refused  |
      | NSE      | 08:59:59 next day | refused  |
      | NFO      | 15:16             | refused  |
      | CDS      | 16:45             | refused  |
      | MCX      | 23:29             | accepted |
      | MCX      | 23:30             | refused  |
      | NCDEX    | 17:00             | refused  |
      | CRYPTO   | 02:00 next day    | accepted |

  # Source: src-tauri/src/sandbox/placement.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "a_reducing_mis_order_is_allowed_after_square_off_time"
  @FR-SBX-26
  Scenario: Reducing a position after the square-off time
    Given 10 SBIN still held in MIS at 15:20 IST
    When the trader sells 4 in MIS
    Then the order fills and 6 are left
    But a MIS buy of 1 is refused

  # Source: src-tauri/src/sandbox/expiry.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "an_expiring_index_option_settles_at_1530_at_ltp"
  # Test: src-tauri/tests/it/sandbox_schedule.rs "on_an_index_expiry_day_the_expiring_index_contracts_settle_at_1530"
  # Test: src-tauri/tests/it/sandbox_schedule.rs "the_expiring_index_contracts_orders_end_and_its_book_settles_at_1530"
  @FR-SBX-27
  Scenario: An option held to its expiry
    Given 65 of a NIFTY call that expires today, bought at 150
    When it is 15:30 IST and the call last traded at 180
    Then the position is closed with a realized P&L of 1,950
    And a contract of a later expiry is still open

  # Source: src-tauri/src/sandbox/holdings.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "t1_at_midnight_moves_yesterdays_cnc_and_leaves_todays"
  @FR-SBX-28
  Scenario: Shares move to the holdings overnight
    Given 10 SBIN bought at 800 in CNC on Monday
    When it is 00:00 IST on Tuesday
    Then the holdings show 10 SBIN at 800
    And the position book no longer shows them
    And shares bought after midnight stay in the position book

  # Source: src-tauri/src/sandbox/session.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "todays_realized_pnl_resets_at_the_0300_boundary_and_all_time_is_kept"
  # Test: src-tauri/tests/it/sandbox_web_scenarios.rs "a_closed_position_with_todays_pnl_stays_visible_until_the_boundary"
  @FR-SBX-29
  Scenario: The day ends at 03:00
    Given a trade closed on Monday with a profit of 100
    When it is 02:59 IST on Tuesday
    Then today's realized P&L is 100
    When it is 03:00 IST
    Then today's realized P&L is 0
    And the all-time realized P&L is 100
    And the closed position is no longer listed

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "the_snapshot_runs_at_2359_on_trading_days_only"
  # Test: src-tauri/tests/it/sandbox_schedule.rs "the_apps_pnl_snapshot_follows_the_market_calendar"
  @FR-SBX-30
  Scenario: The P&L history of a trading day
    Given a profit of 50 on Friday in shares
    When Friday and Saturday have passed
    Then My P&L has a row for Friday with 50
    And none for Saturday, nor for a market holiday

  # Source: src-tauri/src/sandbox/catch_up.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "catch_up_after_the_app_was_closed_for_two_days_runs_what_was_missed_in_order"
  @FR-SBX-31
  Scenario: The app was closed for two days
    Given on Monday an open MIS position in SBIN, a CNC buy in INFY and a closed trade
    And the app was closed before 15:15 IST
    When the app starts on Wednesday at 09:00 IST
    Then the SBIN position is settled at its last known price
    And INFY is in the holdings
    And today's realized P&L is 0
    And My P&L has a row for Tuesday
    And starting again changes nothing more

  # -------------------------------------------------------------------- GTT

  # Source: src-tauri/src/sandbox/gtt.rs
  # Test: src-tauri/tests/it/sandbox_gtt.rs "test_placement_blocks_margin_and_cancel_returns_it_exactly"
  # Test: src-tauri/tests/it/sandbox_gtt.rs "test_oco_blocks_the_larger_leg_not_both"
  # Test: src-tauri/tests/it/sandbox_gtt.rs "test_expiry_releases_margin"
  @FR-SBX-32
  Scenario: What a waiting GTT holds
    Given a GTT to buy 10 ZEEL at 95 in CNC
    Then 950 of the balance is held
    And cancelling it, or its expiry, gives the 950 back
    And an OCO with legs worth 940 and 1,210 holds 1,210

  # Source: src-tauri/src/sandbox/gtt/trigger.rs
  # Test: src-tauri/tests/it/sandbox_gtt.rs "an_oco_fires_one_leg_and_cancels_the_other"
  # Test: src-tauri/tests/it/sandbox_gtt.rs "a_buy_on_dip_fires_once_when_the_price_falls_and_places_its_order"
  # Test: src-tauri/tests/it/sandbox_gtt.rs "test_concurrent_sibling_contention_yields_one_winner"
  @FR-SBX-33
  Scenario: An OCO reaches its target
    Given 10 ZEEL held in CNC with an OCO, stop at 95 and target at 120
    When the price rises to 121
    Then the target leg sells the 10 shares
    And the stop leg is cancelled
    And nothing more is sold when the price falls to 90

  # Source: src-tauri/src/sandbox/gtt/trigger.rs
  # Test: src-tauri/tests/it/sandbox_gtt.rs "test_rejected_child_is_not_correlated_and_the_gtt_rearms"
  @FR-SBX-34
  Scenario: A GTT whose order is rejected
    Given a GTT to sell 10 ZEEL at 95 in CNC, and no ZEEL to sell
    When the price falls to 94
    Then its order is rejected
    And the GTT is active again with its margin held

  # ----------------------------------------------------------------- crypto

  # Source: src-tauri/src/sandbox/funds.rs
  # Test: src-tauri/tests/it/sandbox_fills.rs "crypto_contract_value_applies_to_margin_trade_value_and_pnl"
  @FR-SBX-35
  Scenario: Ten Bitcoin contracts
    Given a BTCUSD contract is 0.001 BTC and trades at 60,000
    When the trader buys 10 contracts in NRML
    Then the trade value is 600 and 60 is blocked at 10x
    When the price is 60,100 and the trader closes
    Then the realized P&L is 1

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "indian_square_off_and_the_0300_boundary_never_touch_crypto_positions"
  # Test: src-tauri/tests/it/sandbox_schedule.rs "crypto_mis_positions_trade_24x7_through_sweeps_and_catch_up"
  @FR-SBX-36
  Scenario: Crypto has no closing time
    Given an open MIS position in crypto and one in SBIN
    When every square-off time and 03:00 IST have passed
    Then the SBIN position is closed
    And the crypto position is as it was

  # Source: src-tauri/src/sandbox/squareoff.rs
  # Test: src-tauri/tests/it/sandbox_schedule.rs "crypto_pnl_is_snapshotted_at_weekends_and_equity_keeps_the_trading_calendar"
  @FR-SBX-30 @FR-SBX-36
  Scenario: A weekend with an open crypto position
    Given a crypto position held from Friday to Monday
    And the app was closed on Sunday night
    When the app starts on Monday
    Then My P&L has rows for Friday, Saturday and Sunday

  # Source: src-tauri/src/sandbox/contract_size.rs
  # Test: src-tauri/tests/it/sandbox_contract_size.rs "a_contract_the_broker_dropped_settles_at_its_own_size"
  # Test: src-tauri/tests/it/sandbox_contract_size.rs "a_size_known_nowhere_is_never_guessed"
  # Test: src-tauri/tests/it/sandbox_contract_size.rs "closing_by_hand_says_why_a_size_that_is_not_known_keeps_it_open"
  @FR-SBX-43
  Scenario: A contract the broker no longer lists
    Given 20 contracts of 0.001 BTC are held and have expired
    And the broker's list no longer has the contract
    When the sandbox settles it
    Then its P&L is that of 0.02 BTC
    But a position whose contract size is not known stays open with its margin
    And the position book says why

  # Source: src-tauri/src/sandbox/types.rs
  # Test: src-tauri/tests/it/sandbox_crypto_prices.rs "a_crypto_stop_waits_for_its_own_trigger"
  # Test: src-tauri/tests/it/sandbox_crypto_prices.rs "the_books_and_the_cost_report_show_the_price_in_full"
  @FR-SBX-44
  Scenario: A coin below one rupee
    Given a coin trades at 0.0855
    When the trader places a stop sell with trigger 0.0849
    Then it does not fire at 0.0850 but at 0.0849
    And the books show 0.0849

  # Source: src-tauri/src/quantity.rs
  # Test: src-tauri/tests/it/sandbox_fractional_quantities.rs "a_multiple_of_the_lot_is_ordered_as_given"
  # Test: src-tauri/tests/it/sandbox_fractional_quantities.rs "what_is_bought_and_sold_in_parts_ends_at_zero"
  # Test: src-tauri/tests/it/sandbox_fractional_quantities.rs "a_gtt_keeps_a_fraction_until_its_order_fills"
  # Test: src-tauri/tests/it/sandbox_fractional_orders.rs "an_order_for_a_fraction_goes_through_and_is_announced"
  @FR-SBX-37
  Scenario: A fraction of a coin
    Given a coin trades in lots of 0.01
    When a client buys 0.01 and 0.02 and sells 0.03
    Then nothing is held
    And a smart order with a target position of 0.5 holds exactly 0.5

  # Source: src-tauri/src/sandbox/orders.rs
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_keeps_every_other_exchange_whole_and_the_sandbox_takes_a_fraction"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "sandbox_smart_order_refuses_a_target_that_is_not_whole_lots"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "sandbox_gtt_refuses_a_quantity_that_is_not_whole_lots"
  @FR-SBX-37
  Scenario: Half a contract
    Given 6 BTCUSD futures are held, which trade in whole contracts
    When a client sends a smart order with a target position of 0.5
    Then it is refused with "Quantity must be in multiples of lot size 1"
    And the 6 contracts are still held
    And a GTT for 0.5 is refused too

  # ----------------------------------------------------- what is said about it

  # Source: src/components/sandbox/SandboxModelNote.tsx
  # Test: src/components/sandbox/SandboxModelNote.test.tsx "states every limit of the simulation"
  # Test: src/components/sandbox/SandboxModelNote.test.tsx "says a crypto venue pays only the venue fee"
  # Test: src/pages/SandboxModelNote.pages.test.tsx "is on the Sandbox page"
  # Test: src/pages/SandboxModelNote.pages.test.tsx "is on the Analyzer page"
  @FR-SBX-38
  Scenario: The limits of the simulation are on the page
    When the trader opens the Sandbox or the Analyzer page
    Then it says that orders fill in full or not at all
    And that P&L is shown before charges
    And that CNC buys settle on the next calendar day
    And that prices come from the trader's broker
