Feature: Placing, changing and cancelling orders
  A trader or an API client sends an order once. It goes where the request was
  admitted to, in the size that was asked for, or it is refused with the reason.

  Background:
    Given a trader signed in to OpenAlgo with a broker connected

  # ------------------------------------------------------- where it goes

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  @FR-ORD-05
  Scenario: A regular order is placed
    Given the app is in Live mode
    When a client sends a MARKET order to buy 1 SBIN on NSE to /api/v1/placeorder
    Then the broker receives one order
    And the reply holds the broker's order id
    And the order is announced to the open pages as placed

  # Source: src-tauri/src/services/order_router.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "analyzer_mode_never_reaches_the_broker_and_publishes_analyze_events"
  @FR-ORD-02
  Scenario: Analyzer mode keeps every order away from the broker
    Given the app is in analyzer mode
    When a client places, modifies, cancels and closes through the API
    Then every request is answered by sandbox mode
    And the broker receives nothing

  # Source: src-tauri/src/services/order_router.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "an_unreadable_analyzer_mode_refuses_orders_and_sends_nothing_live"
  @FR-ORD-03
  Scenario: The mode cannot be read
    Given the saved analyzer mode cannot be read
    When a client places an order
    Then the order is refused
    And neither the broker nor sandbox mode receives it

  # Source: src-tauri/src/services/options_order_service.rs
  # Test: src-tauri/tests/it/options_destination.rs "a_live_options_split_stays_live_when_analyzer_mode_turns_on_between_chunks"
  # Test: src-tauri/tests/it/options_destination.rs "an_options_order_stays_on_its_side_when_the_toggle_flips_while_it_resolves"
  @FR-ORD-01
  Scenario: Switching the mode in the middle of an order does not split it
    Given an options order in Live mode that goes out in several chunks
    When analyzer mode is switched on after the first chunk
    Then the remaining chunks go to the broker as well
    And none of them goes to sandbox mode

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/options_destination.rs "a_live_options_split_is_not_queued_in_part_when_semi_auto_turns_on"
  @FR-ORD-01
  Scenario: Switching to Semi-Auto in the middle of an order does not queue half of it
    Given an options order in Live mode that goes out in several chunks
    When the trader switches to Semi-Auto after the first chunk
    Then every chunk goes to the broker
    And the Action Center stays empty

  # Source: src-tauri/src/services/live_owner.rs
  # Test: src-tauri/src/services/live_owner.rs "only_another_broker_or_account_is_refused"
  # Test: src-tauri/tests/it/strategy/broker_binding.rs "a_stop_hit_while_logged_in_elsewhere_is_reported_once_and_sends_nothing"
  @FR-ORD-04
  Scenario: A strategy's exit never goes to another broker
    Given a Live strategy opened a position at Zerodha
    And the trader is now logged in to Fyers
    When the strategy's stop is hit
    Then nothing is sent to Fyers
    And the trader is told once that the exit was refused
    And the exit goes out when the trader is logged in to Zerodha again

  # ------------------------------------------------------- kinds of order

  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/src/services/order_service/smart.rs "smart_order_decision_table"
  @FR-ORD-06
  Scenario Outline: A smart order trades only the difference
    Given the open position in the symbol is <open>
    When a smart order asks for a position of <target>
    Then OpenAlgo <sends>

    Examples:
      | open | target | sends                |
      | 0    | 100    | buys 100             |
      | 100  | 200    | buys 100             |
      | 200  | 100    | sells 100            |
      | 100  | 0      | sells 100            |
      | 100  | -100   | sells 200            |
      | 100  | 100    | sends no order       |

  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/src/services/order_service/smart.rs "smart_order_decision_table"
  @FR-ORD-06
  Scenario: A smart order with no position and no target is a plain order
    Given there is no open position in the symbol
    When a smart order to buy 5 asks for a position of 0
    Then OpenAlgo buys 5, as OpenAlgo web does
    But with a quantity of 0 it sends no order

  # Source: src-tauri/src/brokers/common/mapping.rs
  # Test: src-tauri/tests/it/scalping/carried.rs "a_smart_order_starts_from_the_carried_position"
  # Test: src-tauri/tests/it/scalping/carried.rs "openposition_answers_the_carried_size"
  @FR-ORD-06
  Scenario: A smart order knows a carried position by the broker's word
    Given 65 of an NFO option bought as NRML, which Nubra shows as CNC
    When a client asks for the open NRML position in it
    Then OpenAlgo answers 65
    When a smart order asks for an NRML position of 0
    Then OpenAlgo sells 65

  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/tests/it/broker_unread_routes.rs "kotak_unknown_positions_are_never_flat_through_the_routes"
  # Test: src-tauri/tests/it/broker_unread_routes.rs "groww_close_all_with_the_fno_segment_unread_is_not_complete"
  @FR-ORD-07 @FR-ORD-13
  Scenario: An unreadable position is not taken as no position
    Given the broker's answer about positions cannot be read
    When a client sends a smart order or asks to close all positions
    Then the request is refused
    And no order is sent
    And the reply never says that all positions were squared off

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/src/services/batch_order_service.rs "basket_orders_buy_before_sell"
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  @FR-ORD-08
  Scenario: A basket buys before it sells
    Given a basket with a SELL leg first and a BUY leg second
    When the basket is sent
    Then the BUY leg is placed first
    And the reply gives a result for each leg

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  # Test: src-tauri/tests/it/order_split_bounds.rs "a_split_of_one_or_a_hundred_chunks_keeps_its_exact_sizes"
  @FR-ORD-09
  Scenario: A split order sends full chunks and the rest
    When a client sends 5 shares with a split size of 2
    Then three orders are sent, for 2, 2 and 1

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/tests/it/order_split_bounds.rs "a_split_beyond_the_limit_is_refused_before_its_chunks_are_built"
  @FR-ORD-09
  Scenario: A split into more than 100 orders is refused
    When a client sends 101 shares with a split size of 1
    Then the request is refused with "Total number of orders would exceed maximum limit of 100"
    And nothing is sent

  # Source: src-tauri/src/services/options_order_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  # Test: src-tauri/src/services/schemas.rs "offsets"
  @FR-ORD-10
  Scenario: An options order finds its contract
    When a client asks to buy a call by underlying, expiry and an offset such as ATM or OTM2
    Then OpenAlgo works out the strike from the price of the underlying
    And the reply names the option symbol that was ordered
    And an offset beyond ITM50 or OTM50 is refused

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/webui2.rs "page_order_actions_run_live_with_the_api_results_and_events"
  # Test: src-tauri/tests/it/webui2.rs "the_modify_form_gets_the_prices_the_order_was_placed_at"
  # Test: src/pages/OrderBook.actions.test.tsx "starts from the price the order was placed at"
  @FR-ORD-11
  Scenario: A trader modifies a working order
    Given a LIMIT order is open
    When the trader opens Modify on the Order Book page
    Then the form shows the price the order was placed at
    And saving a new price changes that order at the broker

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/broker_contract.rs "default_cancel_all_uses_lowercase_statuses"
  @FR-ORD-12
  Scenario: Cancel all cancels what is still working
    Given one open order, one waiting stop order and one completed order
    When a client asks to cancel all orders
    Then the open order and the stop order are cancelled
    And the completed order is left alone
    And an order the broker would not cancel is listed as failed

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/broker_contract.rs "default_close_all_squares_off_and_reports_failures"
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  @FR-ORD-13
  Scenario: Closing all positions
    Given a long and a short position are open
    When a client asks to close all positions
    Then a SELL and a BUY of the open sizes are sent
    And the reply is "All Open Positions Squared Off"
    But if the broker refuses one of them, the reply is an error that names it

  # Source: src/lib/trading/restingStops.ts
  # Test: src/lib/trading/restingStops.test.ts "names the stop, what it can do and where to cancel it"
  # Test: src/lib/trading/restingStops.test.ts "says of a delivery stop that it sells from the holdings, not that it opens one"
  # Test: src/lib/trading/restingStops.test.ts "does not count a stop that is %s"
  # Test: src/pages/Positions.test.tsx "tells of a stop order still open after Close and after Close All"
  # Test: src/components/trading/dock/orderActions.test.ts "close and close all tell of a stop order left on the symbol"
  # Test: src/lib/trading/terminalModeSwitch.test.ts "closes a position in the mode it was read in"
  # Test: src/pages/Scalping.restingStops.test.tsx "a position's Close tells of the stops on its symbol"
  @FR-ORD-37
  Scenario: Closing a position with a stop order left on its symbol
    Given a long position in SBIN and a SELL SL-M order for it that has not triggered
    When the trader closes the position on a page of the app
    Then the exit is sent and the stop order stays as it is
    And a message names the stop, and says that it can open a new position
    And of a CNC SELL stop it says that it sells from the holdings instead
    But with no stop order left on SBIN there is no such message

  # Source: src/lib/trading/restingStops.ts
  # Test: src/lib/trading/restingStops.test.ts "tells once for a close all, naming five and counting the rest"
  # Test: src/lib/trading/restingStops.test.ts "names after a close all only the stops on what was open"
  # Test: src/lib/trading/restingStops.test.ts "leaves out the stops of positions a close all could not close"
  # Test: src/lib/trading/restingStops.test.ts "leaves out what a close all in the sandbox did not close"
  # Test: src/pages/Scalping.restingStops.test.tsx "F6 tells of the stops on what it closed, and of no other symbol or exchange"
  @FR-ORD-37
  Scenario: Closing every position with stop orders left
    Given positions in several symbols, each with a stop order
    When the trader presses Close All, or F6 on the scalping terminal
    Then one message names the stop orders still open on what was closed
    But a stop on a symbol without a position is not among them
    And neither is the stop of a position that could not be closed, in Live or in sandbox mode

  # Source: src/lib/trading/restingStops.ts
  # Test: src/lib/trading/restingStops.test.ts "tells of a stop for more than what is left"
  # Test: src/lib/trading/restingStops.test.ts "counts two stops together, and only those that exit this position"
  # Test: src/components/trading/ChartPane.actions.test.tsx "tells after half of a stop larger than the rest, once the half was sent"
  @FR-ORD-37
  Scenario: Closing half of a position from the chart with a stop order for all of it
    Given a long position of 100 SBIN and a SELL SL-M order for 100
    When the trader closes half of it from the chart's menu
    Then the stop order stays as it is
    And a message says that it is larger than the 50 that stay open
    But an order that waits in Action Center brings no such message

  # Source: src/lib/trading/restingStops.ts
  # Test: src/lib/trading/restingStops.test.ts "is said when the read %s"
  # Test: src/lib/trading/restingStops.test.ts "is said when no answer comes, and never holds the close up"
  # Test: src/lib/trading/restingStops.test.ts "is said when the mode was switched after the close, either way"
  # Test: src/lib/trading/restingStops.test.ts "goes by the server's mode where the page still shows the other one"
  @FR-ORD-37
  Scenario: The order book cannot be read after a close
    Given the broker does not answer for the order book
    When the trader closes a position
    Then the position is closed as always
    And a message says that open stop orders could not be checked

  # -------------------------------------------------- validation and size

  # Source: src-tauri/src/services/schemas.rs
  # Test: src-tauri/src/services/schemas.rs "order_schema_messages_match_fixtures"
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-ORD-14
  Scenario Outline: A wrong order is refused before it is sent
    When a client sends an order with <problem>
    Then it is refused with status 400 and a message about that field
    And nothing is sent to the broker

    Examples:
      | problem                          |
      | no symbol                        |
      | an exchange OpenAlgo has not got |
      | an action other than BUY or SELL |
      | an unknown product or price type |
      | a quantity of 0                  |
      | a negative price                 |

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/src/services/order_service.rs "a_quantity_no_broker_takes_is_refused_not_clamped"
  # Test: src-tauri/tests/it/api_v1_quantity.rs "an_oversize_quantity_is_refused_before_dispatch"
  @FR-ORD-15
  Scenario: A size no exchange takes is refused, not reduced
    When a client sends an order for 2,147,483,648 shares
    Then it is refused with "Quantity is larger than any exchange accepts."
    And no smaller order is sent in its place

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/src/services/order_service.rs "fractional_quantities_are_refused_not_truncated"
  # Test: src-tauri/tests/it/order_quantity_safety.rs "a_fractional_target_position_is_refused_live"
  # Test: src-tauri/tests/it/order_quantity_safety.rs "a_fractional_target_position_is_refused_in_the_sandbox"
  @FR-ORD-15
  Scenario: Half a share is not turned into none
    Given an open position of 1 share
    When a smart order asks for a position of 0.5
    Then it is refused
    And the position is not closed

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_places_a_fractional_crypto_order_with_the_saved_leverage"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_books_report_exact_crypto_sizes_like_the_web"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "close_on_the_positions_page_sends_the_exact_size"
  @FR-ORD-16
  Scenario: A fraction of a coin is traded exactly
    Given the trader is logged in to Delta Exchange in Live mode
    When a client buys 0.0005 BTC
    Then the exchange receives 0.0005
    And the books show 0.0005
    And closing the position sells its exact size

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/src/services/batch_order_service.rs "a_crypto_split_keeps_its_fraction"
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_basket_legs_and_splits_carry_a_fraction_of_a_coin"
  @FR-ORD-16
  Scenario: A basket leg and a split order trade a fraction exactly
    Given the trader is logged in to a crypto broker in Live mode
    When a client sends a split order of 2.5 coins in orders of 1
    Then the exchange receives orders of 1, 1 and 0.5
    And a basket leg of 0.0005 BTC reaches the exchange as 0.0005

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "api_keeps_every_other_exchange_whole_and_the_sandbox_takes_a_fraction"
  # Test: src-tauri/tests/it/sandbox_fractional_orders.rs "an_order_for_a_fraction_goes_through_and_is_announced"
  # Test: src-tauri/tests/it/sandbox_fractional_orders.rs "a_split_takes_whole_coins_only"
  @FR-ORD-16
  Scenario: Sandbox mode takes a fraction of a coin in lots
    Given the app is in analyzer mode
    When a client sends a crypto order for 0.0005 of a coin traded in lots of 0.0001
    Then the sandbox holds 0.0005
    And an order for 0.00005 is refused, naming the lot
    And a split order of a fractional total is refused

  # Source: src/components/trading/PlaceOrderDialog.tsx
  # Test: src/components/trading/PlaceOrderDialog.test.tsx "shows the product a crypto order is sent with, and sends the one picked"
  @FR-ORD-36
  Scenario: The product of a crypto order is on the ticket
    Given the trader opens a ticket to sell BTCUSDFUT
    Then it shows the product NRML
    When the trader picks MIS and places the order
    Then the order is sent as MIS
