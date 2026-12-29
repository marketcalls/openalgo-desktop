Feature: The scalping terminal
  A trader sends quick market orders with one key. Every position can carry a
  stop, a target and a trail that OpenAlgo watches until the position is
  really closed, and no exit is ever sent twice.

  Background:
    Given the trader is signed in and a broker is connected
    And the scalping terminal shows NIFTY options with product NRML

  # Entries

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.predefinedStop.test.tsx "One-Click is off. Turn it on to trade."
  @FR-SCL-01
  Scenario: Nothing is sent while One-Click is off
    Given One-Click is off
    When the trader presses Buy Call
    Then the page says "One-Click is off. Turn it on to trade."
    And no order is sent

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.arrowKeys.test.tsx "%s places one order, however long it is held"
  @FR-SCL-02 @FR-SCL-03
  Scenario Outline: The arrow keys trade the selected strikes
    Given One-Click is on and a call and a put strike are selected
    When the trader presses and holds <key>
    Then one market order goes out to <order>
    And holding the key sends nothing more

    Examples:
      | key   | order         |
      | Up    | buy the call  |
      | Down  | sell the call |
      | Right | buy the put   |
      | Left  | sell the put  |

  # Source: src/lib/trading/orderKeys.ts
  # Test: src/pages/Scalping.arrowKeys.test.tsx "only move the highlight while the %s list is open"
  @FR-SCL-02
  Scenario: An arrow key that moves a list is not an order
    Given One-Click is on and the Call Strike list is open
    When the trader presses Down to reach the next strike
    Then the highlight moves to the next strike
    And no order goes out

  # Source: src/lib/trading/orderKeys.ts
  # Test: src/pages/Scalping.arrowKeys.test.tsx "only change the tab while a book tab has the focus"
  # Test: src/pages/Scalping.arrowKeys.test.tsx "are no orders with Alt, Ctrl, Cmd or Shift: Alt and Left is Back"
  # Test: src/lib/trading/orderKeys.test.ts "leaves an arrow that scrolls a focused table"
  # Test: src/lib/trading/orderKeys.test.ts "leaves every arrow while a dialog is open, wherever the focus is"
  @FR-SCL-02
  Scenario Outline: An arrow key with another use is not an order
    Given One-Click is on
    When the trader presses an arrow key <where>
    Then no order goes out

    Examples:
      | where                                 |
      | with a book's tab in focus            |
      | with a scrolling table in focus       |
      | while the stop dialog is open         |
      | together with Alt, Ctrl, Cmd or Shift |

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.arrowKeys.test.tsx "close all and cancel all with One-Click off, from a field and from an open list"
  @FR-SCL-04
  Scenario: Closing and cancelling work with One-Click off
    Given One-Click is off and the trader is typing in the lots field
    When the trader presses F6 and then F7
    Then the scalping positions are closed
    And the open orders are cancelled

  # Source: src/components/scalping/ScalpChart.tsx
  # Test: src/components/scalping/ScalpChart.test.tsx "keeps the arrow keys for order entry and shows the candle countdown"
  @FR-SCL-02
  Scenario: The charts leave the arrow keys to the orders
    Given the charts are shown on the scalping page
    When the trader looks at a chart
    Then the chart has no keyboard shortcuts of its own
    And it counts down to the end of the candle

  # Source: src-tauri/src/scalping/service/orders.rs
  # Test: src-tauri/tests/it/scalping.rs "order_validation_matches_the_web"
  @FR-SCL-05
  Scenario Outline: An entry the terminal cannot stand behind is refused
    When an entry for a NIFTY option with lot size 65 is sent with <fault>
    Then it is refused with "<message>"
    And nothing reaches the broker

    Examples:
      | fault                 | message                                             |
      | product CNC           | Invalid product for NFO: CNC                        |
      | quantity 100          | quantity must be a whole number of lots (lot size 65) |
      | 21 lots               | quantity exceeds the 20-lot cap                     |
      | quantity 0            | quantity must be positive                           |
      | quantity 200000       | quantity exceeds the safety limit                   |

  # Source: src/pages/Scalping.tsx
  # Source: src-tauri/src/scalping/service/mod.rs
  # Test: src/pages/Scalping.predefinedStop.test.tsx "asks for 50 strikes either side of ATM"
  # Test: src-tauri/tests/it/scalping.rs "the_strike_ladder_is_structure_only_unless_quotes_are_asked_for"
  @FR-SCL-06
  Scenario: The strike lists are long and cheap
    When the trader opens the Call list
    Then it reaches 50 strikes either side of ATM
    And one quote was read, for the underlying

  # Source: src-tauri/src/scalping/service/orders.rs
  # Test: src-tauri/tests/it/scalping.rs "an_entry_is_placed_and_tracked_in_its_mode"
  @FR-SCL-07 @FR-SCL-09
  Scenario: An entry reaches the broker and joins the scalping list
    Given analyzer mode is off
    When the trader buys 2 lots of a call
    Then the broker receives a buy of 130
    And the call is in the Live scalping list
    And it is not in the sandbox list

  # Source: src-tauri/src/scalping/service/orders.rs
  # Test: src-tauri/tests/it/scalping.rs "an_entry_is_tracked_on_the_side_it_was_sent_to"
  @FR-SCL-08
  Scenario: Switching the mode while an entry is on its way
    Given a Live entry has reached the broker and its answer is awaited
    When the trader switches to analyzer mode before the answer comes
    Then the position is in the Live scalping list
    And Close All in Live mode still finds it

  # Positions and closing

  # Source: src-tauri/src/scalping/store.rs
  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/tests/it/scalping.rs "close_all_flattens_only_the_scalping_list_freeze_safe"
  # Test: src-tauri/tests/it/scalping.rs "exit_chunks_are_whole_lots"
  @FR-SCL-09 @FR-SCL-10
  Scenario: Close All closes the scalping positions and nothing else
    Given the trader holds 60 lots of a NIFTY call opened from the terminal
    And 10 shares of SBIN bought elsewhere
    When the trader presses Close All Positions
    Then sells of 1755, 1755 and 390 go out, each a whole number of lots
    And SBIN is untouched

  # Source: src-tauri/src/scalping/service/orders.rs
  # Test: src-tauri/tests/it/scalping.rs "close_leg_validates_and_refuses_part_lots"
  @FR-SCL-11
  Scenario: Part of a lot cannot be closed
    Given the trader holds NIFTY options with lot size 65
    When a close of 50 is asked for
    Then it is refused because the quantity is not a whole number of lots
    And a close of 65 goes out as one sell order

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/behind_books.rs "a_close_before_the_book_shows_the_entry_says_so"
  # Test: src-tauri/tests/it/scalping/behind_books.rs "close_all_says_what_the_book_does_not_show_yet"
  @FR-SCL-50
  Scenario: Close All right after a buy says what it could not close
    Given the trader holds 65 of a call and buys 65 more
    And the order book shows the buy filled while the position book still shows 65
    When the trader presses Close All Positions
    Then 65 are sold
    And the message says that 65 more are not in the position book yet and to close again

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/behind_books.rs "a_close_says_what_it_held_back_for_an_order_the_book_may_not_show"
  # Test: src-tauri/tests/it/broker_unread_books/samco_record.rs "a_close_at_samco_says_what_it_did_not_send"
  @FR-SCL-50
  Scenario: A Close right after a sell says what it held back
    Given the trader holds 195 of a call and the position book does not answer before the next order
    And 65 are sold with the Sell key and the position book shows 130
    When the trader presses Close All Positions
    Then 65 are sold
    And the message says that 65 more may still be open and to press Close again in half a minute

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping/unseen_fills.rs "a_close_says_what_a_fill_it_has_not_seen_leaves_open"
  # Test: src-tauri/tests/it/scalping/unseen_fills.rs "a_close_is_whole_when_the_open_order_takes_the_rest"
  @FR-SCL-50
  Scenario: A Close before the fill of a sell was seen says what may stay open
    Given the trader holds 195 of a call and sells 65 with the Sell key
    And that order has filled and the position book shows 130
    And OpenAlgo has not seen the fill in the order book yet
    When the trader presses Close All Positions
    Then 65 are sold
    And the message names the order and says that 65 more may still be open and to press Close again in a few seconds

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/unseen_fills.rs "a_row_that_shows_more_than_the_book_says_what_was_not_closed"
  # Test: src-tauri/tests/it/scalping/unseen_fills.rs "a_row_that_shows_what_the_book_does_is_closed"
  @FR-SCL-50
  Scenario: A Close on a row that shows more than the position book says what it could not close
    Given the trader holds 195 of a call, sells 65 and buys 65 again within seconds
    And the position book shows the sell and not yet the buy
    And the row still shows 195
    When the trader presses Close on the row
    Then 130 are sold
    And the message says that 65 more are not in the position book yet and to close again

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Source: src-tauri/src/services/order_service/smart.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "no_way_out_sells_again_what_the_stop_has_sold"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "a_stop_that_fires_during_any_close_sells_nothing_more"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "in_the_sandbox_no_way_out_sells_again_what_the_stop_has_sold"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "in_the_sandbox_a_stop_sells_nothing_beside_a_close_that_waits"
  # Test: src-tauri/tests/it/agent_orders.rs "the_agents_close_sells_nothing_more_than_the_stop_did"
  # Test: src-tauri/tests/it/agent_orders.rs "a_stop_that_fires_during_the_agents_close_sells_nothing_more"
  # Test: src-tauri/tests/it/agent_orders.rs "in_the_sandbox_the_agents_close_and_a_stop_sell_it_once"
  @FR-SCL-70
  Scenario Outline: A stop and a close from another page never sell the same position twice
    Given the trader holds 65 of a call with a stop on it, and a put without one
    And the price goes beyond the stop <when> the trader closes with <way>
    When both have been answered and the position book still shows the 65
    Then 65 of the call were sold, once
    And Close All has closed the put too

    Examples:
      | way                              | when        |
      | Close on the Positions page      | just before |
      | Close on the Positions page      | while       |
      | Close All on the Positions page  | just before |
      | Close All on the Positions page  | while       |
      | closeposition from an API client | just before |
      | closeposition from an API client | while       |
      | the Agent's close                | just before |
      | the Agent's close                | while       |

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_beside_a_stop_says_what_is_still_open"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_in_the_sandbox_counts_the_position_with_a_stop"
  @FR-SCL-70
  Scenario: Close All beside a stop says what is still open
    Given the trader holds a call with a stop on it, and a put without one
    And the broker refuses the exit of both
    When the trader presses Close All on the Positions page
    Then the message names both, that they are still open, and why

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/tests/it/broker_unread_books/close_all.rs "close_all_at_samco_beside_a_stop_goes_by_both_lists"
  # Test: src-tauri/tests/it/broker_unread_books/close_all.rs "close_all_at_samco_says_when_a_list_was_not_read"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_beside_a_stop_names_the_exchanges_that_were_not_read"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_after_a_filled_stop_does_not_call_the_position_open"
  @FR-SCL-70
  Scenario: Close All beside a stop goes by what the account holds
    Given the trader holds a call at Samco with a stop on it
    And a put carried over from yesterday that Samco's list of today does not have
    When the trader presses Close All on the Positions page
    Then the call and the put are sold
    And a size that Samco's lists show differently is sold as far as it is certain
    And the message says what may still be open, instead of reporting success

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_closes_what_is_held_when_it_comes_to_a_position"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_waits_for_a_close_of_the_same_position"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_leaves_a_position_to_a_stop_that_was_set_meanwhile"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_sends_nothing_for_a_position_it_cannot_read_again"
  @FR-SCL-70
  Scenario Outline: A position changes while Close All is at another one
    Given the trader holds a call with a stop on it, and 65 of a put without one
    And Close All is waiting for the broker's answer for the call
    When <what happens> to the put
    Then Close All <does> when it comes to it

    Examples:
      | what happens                              | does                              |
      | a Close on its row sells all of it        | sends nothing for it              |
      | a strategy turns it into 65 short         | buys 65 back                      |
      | a stop is set, is hit and sells all of it | sends nothing for it              |
      | an answer without the positions comes     | sends nothing for it and names it |

  # Source: src-tauri/src/services/order_service/close_all.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_asks_again_at_a_broker_with_one_read_a_second"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_asks_twice_for_a_position_and_then_names_it"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "a_stop_hit_before_close_all_asks_again_sells_once"
  @FR-SCL-70
  Scenario: Close All at a broker that answers one read of the positions a second
    Given the trader holds a call with a stop on it, and a put without one
    And the broker refuses a read that comes within a second of the last one, or leaves the exchange out of its answer
    When the trader presses Close All on the Positions page
    Then OpenAlgo reads the position again after a second, once
    And the call and the put are sold, each once
    But if the broker refuses that read too, nothing is sent for the position and the message names it

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_names_a_buy_that_the_position_book_does_not_show"
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_does_not_take_a_resting_order_for_a_position"
  @FR-SCL-70
  Scenario: Close All right after a Buy on the Scalping page
    Given a Buy of 65 of a call has just filled and the position book does not show it yet
    And the trader holds a put
    When the trader presses Close All on the Positions page
    Then the put is sold
    And the message says that the call may still be open, instead of reporting success
    But an order that has rested at the broker for a minute is not called a position

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "close_all_says_what_an_exit_on_its_way_leaves_open"
  # Test: src-tauri/tests/it/scalping/unseen_fills.rs "what_two_orders_leave_is_not_the_size_of_the_buy"
  @FR-SCL-70
  Scenario Outline: Close All while an exit of a new position is on its way
    Given a Buy of <bought> of a call, and a Close of 65 of it sent before OpenAlgo saw the Buy fill
    And the Buy has filled since, and the Close <close>
    And the position book shows nothing of the call
    When the trader presses Close All on the Positions page
    Then the message says <message>

    Examples:
      | bought | close                    | message                                                                       |
      | 65     | was not seen to fill yet | that an exit for the call is not filled yet                                   |
      | 65     | has filled               | that all open positions are squared off                                       |
      | 130    | was not seen to fill yet | that an exit is not filled yet, and that 65 more are not in the position book |
      | 130    | has filled               | that the position book does not show 65 from the last orders                  |

  # Source: src-tauri/src/services/ui_order_service.rs
  # Test: src-tauri/tests/it/scalping/every_way_out.rs "a_close_pressed_before_a_mode_switch_sends_nothing_in_either_mode"
  @FR-SCL-70 @FR-ACC-23
  Scenario: A close pressed before a mode switch touches neither stop
    Given a call is held in Live and in Sandbox, with a stop on it in both
    And the Positions page shows Live while OpenAlgo was switched to Sandbox
    When the trader presses Close or Close All
    Then nothing is sent in either mode and the trader is told of the switch

  # Source: src-tauri/src/scalping/monitor/shares.rs
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "whoever_closes_the_position_ends_the_workflows_share"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "whoever_closes_the_sandbox_position_ends_the_workflows_share"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "a_stop_and_a_close_end_the_share_once"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "a_part_that_is_closed_is_the_terminals_own_trade"
  @FR-SCL-71
  Scenario: What a workflow holds ends when the terminal closes the position
    Given a workflow bought 65 of a call and the trader set a stop on it
    When the stop, a Close, F6 or a Sell of all 65 closes the position
    Then the workflow's Strategy P&L holds nothing of it any more
    And a Close or a Sell of only a part leaves the workflow what it bought

  # Source: src-tauri/src/scalping/monitor/shares.rs
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "an_exit_that_holds_a_part_back_leaves_the_share_open"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "an_exit_beside_a_buy_not_shown_yet_leaves_as_much_open"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "an_exit_before_a_fill_was_seen_leaves_the_share_open"
  # Test: src-tauri/tests/it/broker_unread_books/samco_record.rs "an_exit_of_what_is_certain_at_samco_leaves_the_share_open"
  # Test: src-tauri/tests/it/broker_unread_books/samco_record.rs "a_sell_at_samco_ends_no_share_while_more_may_be_held"
  @FR-SCL-71
  Scenario: An exit that may leave a part open ends no share
    Given a workflow holds 195 of a call and 65 were sold with the Sell key
    And the position book may not show that sale yet
    When a stop or a Close sells the 65 that are certain
    Then the workflow keeps its 195 and the sales count as Scalping's own
    And the workflow holds nothing once an exit has closed the rest

  # Source: src-tauri/src/scalping/monitor/shares.rs
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "a_refused_part_leaves_its_share_until_the_next_exit"
  # Test: src-tauri/tests/it/scalping/strategy_shares.rs "an_order_found_later_is_booked_once"
  @FR-SCL-71
  Scenario: A share ends with the orders that were filled, and once
    Given a workflow holds a call that a stop closes in two orders
    When the broker refuses the second, or answers one of them only later
    Then the workflow keeps the share of the refused order until the next exit
    And an order found in the order book later is counted once

  # Source: src/lib/scalpingRows.ts
  # Test: src/lib/scalpingRows.test.ts "takes net qty from the positionbook (authoritative), not trade imbalance"
  # Test: src/lib/scalpingRows.test.ts "scopes rows to trackedKeys"
  @FR-SCL-09 @FR-SCL-12
  Scenario: A closed position reads flat
    Given the day's trades of a call sold 65 more than they bought
    And the broker's position book no longer shows the call
    When the trader looks at the position table
    Then the call has quantity 0

  # Source: src/lib/scalpingTick.ts
  # Test: src/lib/scalpingTick.test.ts "uses FRESH WebSocket values when present"
  # Test: src/lib/scalpingTick.test.ts "falls back to MultiQuotes for ltp/OHLC when WS is stale"
  @FR-SCL-13
  Scenario Outline: An old live price gives way to a quote
    Given the last live price of a strike came <age> ago
    When the page draws the strike
    Then it shows <source>

    Examples:
      | age       | source           |
      | 1 second  | the live price   |
      | 9 seconds | the polled quote |

  # Source: src/lib/scalpingRows.ts
  # Test: src/pages/Scalping.stops.test.tsx "gets a stop from its row although its average price is text"
  @FR-SCL-41
  Scenario: A stop can be set on a Live position
    Given a Live position of 75 bought at 83.74
    When the trader sets a stop at 78 from its row
    Then the stop is saved for the position

  # Source: src/lib/scalpingRows.ts
  # Test: src/pages/Scalping.stops.test.tsx "has no P&L, and the total no MTM, while its last price is not known"
  # Test: src/lib/scalpingRows.test.ts "shows no P&L with %s, never a loss against 0"
  @FR-SCL-41
  Scenario: A P&L without a price is not a loss
    Given a long position whose contract has no price yet
    When the trader looks at the position table
    Then its P&L and the MTM show "--"

  # Source: src/lib/scalpingReads.ts
  # Test: src/pages/Scalping.stops.test.tsx "are not known on %s: Close is there, and the MTM is --"
  # Test: src/pages/Scalping.stops.test.tsx "are not said to be none when nothing is held"
  # Test: src/pages/Scalping.stops.test.tsx "are not said to be none while the scalping list is not read"
  # Test: src/lib/scalpingRows.test.ts "knows only the open position while the trades of the day are not read"
  @FR-SCL-41
  Scenario: Trades that have not been read are not a P&L of 0
    Given a Live position of 75 left of 150, with a loss booked today
    When the page has read its positions, and the day's trades are on their way or could not be read
    Then the position can be closed from its row
    And its booked P&L, its P&L, its buy and sell columns and the MTM show "--"
    And the Trade Book tab says that the trades are being read, or could not be read

  # Source: src/components/scalping/SetSLDialog.tsx
  # Test: src/pages/Scalping.stops.test.tsx "without an average is measured from the last price its row shows"
  # Test: src/components/scalping/SetSLDialog.test.tsx "measures the stop from the last price, as the average is not known"
  @FR-SCL-41
  Scenario: A stop on a position whose average is not known
    Given a Live position whose average the broker did not give, with 110 as its row's last price
    When the trader opens the stop dialog from its row
    Then the dialog shows "--" as the entry and 110 as the last price
    And a stop at 100 can be saved

  # Source: src/hooks/useUnderWay.ts
  # Test: src/pages/Scalping.stops.test.tsx "is off until it is answered, so a second press sends nothing"
  # Test: src/pages/Scalping.stops.test.tsx "is on again after a request that failed, and holds no other row up"
  @FR-SCL-40
  Scenario: A second press on Close before the answer sends nothing
    Given a long position of 75
    When the trader presses Close twice before the first press is answered
    Then one exit of 75 is sent
    And Close is on again once it is answered
    And F6 works all the while

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.stops.test.tsx "holds up no Close of the same contract in the other mode"
  @FR-SCL-40
  Scenario: A Close under way in Live does not hold up the sandbox's
    Given a Close of a Live position that has no answer yet
    And a sandbox position in the same contract
    When the page shows Analyzer and the trader presses Close there
    Then the sandbox position's exit is sent

  # Source: src-tauri/src/scalping/service/mode.rs
  # Test: src-tauri/tests/it/scalping_page.rs "a_request_from_a_page_showing_the_other_mode_sends_and_saves_nothing"
  # Test: src/pages/Scalping.stops.test.tsx "is sent with a Close, and a refusal is shown and the page follows"
  @FR-SCL-39
  Scenario: A page that shows the other mode sends nothing
    Given the page shows Analyzer and OpenAlgo was switched to Live elsewhere
    When the trader presses Close on a position
    Then no order is sent to the broker
    And the page says OpenAlgo is in Live mode and shows Live

  # Source: src-tauri/src/scalping/service/mode.rs
  # Test: src-tauri/tests/it/scalping_page.rs "the_stop_of_a_live_entry_is_never_saved_for_the_sandbox"
  @FR-SCL-39
  Scenario: The stop of a Live entry is never saved for the sandbox
    Given a predefined stop is on and an entry is on its way to the broker
    When OpenAlgo is switched to analyzer mode before the entry is answered
    Then no stop is saved for the sandbox
    And the Live position has its stop

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.stops.test.tsx "turns One-Click off when it was the wrong one, so the next key press is no order"
  @FR-SCL-39
  Scenario: The key press after a refusal is not an order
    Given the page shows Analyzer with One-Click on and OpenAlgo was switched to Live elsewhere
    When the trader presses the Buy Call key twice
    Then no order is sent to the broker
    And the page says that One-Click is off now

  # Source: src/hooks/useModeSwitchedElsewhere.ts
  # Test: src/pages/Scalping.stops.test.tsx "that was switched elsewhere turns One-Click off and is told"
  # Test: src/pages/Scalping.stops.test.tsx "that the trader switches on this page leaves One-Click on"
  @FR-SCL-39
  Scenario: One-Click goes off when the mode is switched elsewhere
    Given the page shows Analyzer with One-Click on
    When OpenAlgo is switched to Live from Telegram
    Then the page shows Live and says that One-Click is off now
    And a key press sends no order

  # Source: src/lib/trading/bookMode.ts
  # Test: src/pages/Scalping.stops.test.tsx "is never the sandbox under Live, so its Close is no real order"
  # Test: src/pages/Scalping.stops.test.tsx "has no %s of the other mode"
  # Test: src/pages/Scalping.stops.test.tsx "is not widened by the scalping list of the other mode"
  # Test: src/hooks/useTrailingSL.ack.test.ts "never takes the list of the other mode, not even an empty one"
  # Test: src-tauri/tests/it/scalping_page.rs "the_scalping_list_and_the_stops_name_their_mode"
  @FR-SCL-43
  Scenario: A sandbox position never stands on the page in Live mode
    Given OpenAlgo was switched to Analyzer elsewhere while the page still shows Live
    When the page reads its positions and is told of the switch only afterwards
    And OpenAlgo goes back to Live, where nothing is held
    Then the sandbox position is not on the page
    And no order is sent to the broker

  # Source: src/hooks/useModePeriod.ts
  # Test: src/pages/Scalping.stops.test.tsx "is read again after a mode change before a Close is possible"
  # Test: src/pages/Scalping.stops.test.tsx "is read again after a refusal of %s"
  # Test: src/pages/Scalping.stops.test.tsx "is read again when the page opens, as the mode can have changed meanwhile"
  @FR-SCL-43
  Scenario: After a mode change the positions are read again before a Close
    Given a Live position of 75 on the page, sold down to 30 at the broker while the page showed Analyzer
    When the page shows Live again
    Then no position can be closed from its row until the positions have been read
    And Close then sends an exit of 30

  # Source: src/pages/Scalping.tsx
  # Test: src/pages/Scalping.stops.test.tsx "says so when it could not be read, and not that nothing is held"
  @FR-SCL-43
  Scenario: Positions that could not be read are not shown as none
    Given the page changes to Live mode
    When its positions cannot be read
    Then the page says so and does not say that there are no positions

  # Source: src/lib/scalpingReads.ts
  # Test: src/pages/Scalping.stops.test.tsx "are read again by themselves until the %s is there"
  # Test: src/pages/Scalping.stops.test.tsx "are not read again once the page is left"
  # Test: src/pages/Scalping.stops.test.tsx "are not looked for at the broker in Analyzer"
  @FR-SCL-43
  Scenario: Positions that could not be read are asked for again
    Given the page is opened while the broker's position book cannot be read
    When the trader waits on the page
    Then the positions are asked for again, at most every 5 seconds, until they are read
    And the page says meanwhile to close a position that cannot wait in the broker's own app

  # Source: src/lib/scalpingReads.ts
  # Test: src/pages/Scalping.stops.test.tsx "are never shown with older trades once the %s is there"
  # Test: src/pages/Scalping.stops.test.tsx "are not asked for sooner when the scalping list comes back first"
  # Test: src/pages/Scalping.stops.test.tsx "are the only ones that have the other lists read twice"
  @FR-SCL-43
  Scenario: Positions that come back are not shown with older trades
    Given half of a Live position of 150 was sold, and the broker's position book cannot be read
    And the page has read the day's trades
    When the trader sells the other half in the broker's own app
    And the positions are read again
    Then the booked P&L and the MTM show "--" until the trades have been read again too
    And the MTM then holds the loss of both sales

  # Setting stops

  # Source: src/lib/scalpingPredefinedStop.ts
  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src/pages/Scalping.predefinedStop.test.tsx "goes with the order, measured from a live tick, and is left to OpenAlgo"
  # Test: src/pages/Scalping.predefinedStop.test.tsx "names no price to measure from when the feed has %s"
  # Test: src-tauri/tests/it/scalping/server_stop.rs "levels_without_a_price_are_measured_from_the_servers"
  @FR-SCL-14
  Scenario Outline: A predefined stop is measured from a fresh price
    Given a predefined stop of 10 points is on
    And the live price is 150, received <age> ago
    And a quote read now says 200
    When the trader buys the call
    Then the stop is saved at <stop>

    Examples:
      | age         | stop |
      | a moment    | 140  |
      | one minute  | 190  |

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "an_order_without_any_price_is_told_and_gets_its_stop_with_one"
  @FR-SCL-15
  Scenario: The trader is told when no stop could be set
    Given a predefined stop is on
    And there is neither a live price nor a quote for the call
    When the trader buys the call
    Then the order is placed
    And the trader is told that its predefined stop is not set
    When there is a price
    Then the stop is set

  # Source: src/lib/scalpingPredefinedStop.ts
  # Test: src/pages/Scalping.predefinedStop.test.tsx "does not send an entry while the enabled stop-loss has no usable value"
  @FR-SCL-16
  Scenario: No entry goes out with an empty predefined stop
    Given the predefined stop is ticked and its value is empty
    When the trader presses Buy Call
    Then the page says "Order not sent. Enter a stop-loss above 0, or untick SL."
    And no order is sent

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "getting_out_by_key_sets_no_stop_on_the_other_side"
  @FR-SCL-44
  Scenario: A Sell that takes from a long leaves its stop alone
    Given a long position with a stop at 95
    And a predefined stop of 5 points is on
    When the trader sells the position with the Sell key
    Then no stop for a short position is set
    And the stop at 95 goes once the position is closed

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "a_turned_position_gets_its_stop_once_it_is_proven"
  # Test: src-tauri/tests/it/scalping/server_stop.rs "adding_replaces_the_stop_only_when_the_order_fills"
  # Test: src-tauri/tests/it/scalping/sequences.rs "the_stop_ends_on_the_side_that_is_held"
  # Test: src-tauri/tests/it/scalping/three_orders.rs "three_orders_in_any_order_end_with_the_right_stop"
  @FR-SCL-44
  Scenario: The stop of an order that turns a position waits for proof
    Given a long position of 65 with a stop at 95
    And a predefined stop of 5 points is on and the price is 100
    When the trader sells 130 and the broker accepts the order
    Then the stop at 95 stays
    When the order book shows the order filled
    Then a stop at 105 is set for the short position

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "an_order_nobody_can_see_is_told_once_and_still_gets_its_stop"
  @FR-SCL-44
  Scenario: The trader is told when nothing shows what became of the order
    Given an order that turns a position was accepted
    When neither the order book nor the position book shows it for 10 seconds
    Then the trader is told once that its predefined stop is not set, and what to check
    When the order book shows the order filled
    Then its stop is set

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "a_restart_sets_the_stop_of_an_order_that_filled_meanwhile"
  @FR-SCL-14
  Scenario: A predefined stop is set after a restart
    Given an order that turns a position was accepted
    When OpenAlgo is closed before the order fills and is started again
    Then the stop is set for the position that is held

  # Source: src/hooks/useTrailingSL.ts
  # Source: src/components/scalping/SetSLDialog.tsx
  # Test: src/hooks/useTrailingSL.ack.test.ts "a save the request never completed shows no stop and says to treat the position as unprotected"
  # Test: src/components/scalping/SetSLDialog.test.tsx "stays open when the save failed"
  # Test: src/components/scalping/SetSLDialog.test.tsx "stays open when removing the stop failed"
  @FR-SCL-17
  Scenario: A stop that was not saved is not shown
    Given the trader enters a stop for a position
    When saving it fails
    Then the position shows no stop
    And the page says to treat the position as not protected unless its row shows a stop
    And the dialog stays open

  # Source: src-tauri/src/scalping/service/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "stop_loss_states_round_trip_with_validation"
  @FR-SCL-18
  Scenario: Stops belong to derivatives, and to one mode
    When a stop is sent for a contract on NSE
    Then it is refused
    When a stop is saved for a Live NFO position
    Then the Live list shows it and the sandbox list does not

  # Source: src/components/scalping/SetSLDialog.tsx
  # Test: src/components/scalping/SetSLDialog.test.tsx "says before Save that the stop goes back, with both prices"
  @FR-SCL-42
  Scenario: The dialog says when Save moves the stop back
    Given a long position's stop was set at 95 and has trailed to 120
    When the trader opens the dialog and unticks trailing
    Then the dialog says that saving puts the stop back from 120 to 95

  # Source: src/components/scalping/SetSLDialog.tsx
  # Test: src/components/scalping/SetSLDialog.test.tsx "leaves the level it has trailed to alone when only the target changes"
  @FR-SCL-42
  Scenario: A new target does not move a trailed stop back
    Given a long position's stop was set at 95 and has trailed to 120
    When the trader sets only a target of 130
    Then the stop is still 120

  # Source: src/components/scalping/StopNote.tsx
  # Test: src/pages/Scalping.stops.test.tsx "says Not watched while no price reaches the stop"
  # Test: src/pages/Scalping.stops.test.tsx "says Not known when nobody has said (%s)"
  @FR-SCL-45
  Scenario: A stop without prices is marked on its row
    Given a long position has a stop
    When no prices reach OpenAlgo for its contract
    Then the row says "Not watched" and that the trader must watch the position

  # Source: src/components/scalping/StopNote.tsx
  # Test: src/pages/Scalping.stops.test.tsx "says Wrong side when the stop is for a short and a long is held"
  @FR-SCL-45
  Scenario: A stop for the other side is marked on its row
    Given a stop was set for a short position
    When the position is long
    Then the row says "Wrong side" and asks the trader to set the stop again

  # Source: src/components/scalping/StopNote.tsx
  # Test: src/pages/Scalping.stops.test.tsx "says On hold, and for which order, while the stop sends nothing beside it"
  @FR-SCL-45
  Scenario: A stop that waits for an order is marked on its row
    Given a long position has a stop
    When an order sent earlier may still close the position
    Then the row says "On hold" and names that order

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping/behind_books.rs "a_stop_saved_on_an_old_row_does_not_replace_the_right_one"
  # Test: src-tauri/tests/it/scalping/behind_books.rs "a_stop_saved_on_the_row_of_a_closed_position_is_refused"
  # Test: src/hooks/useTrailingSL.ack.test.ts "shows why the server refuses the stop itself, and keeps the one it has"
  @FR-SCL-49
  Scenario: A stop for the side that was just left is not saved
    Given a sell of 130 has turned 65 long to 65 short
    And the position book still shows 65 long
    When the trader sets a stop on that row
    Then it is not saved, and the message says that 65 short are held now
    And the stop of the short position stays

  # Watching

  # Source: src-tauri/src/risk/position.rs
  # Test: src-tauri/src/risk/tests.rs "scalping_stop_boundaries"
  # Test: src-tauri/src/risk/tests.rs "scalping_target_boundaries_and_stop_priority"
  @FR-SCL-19
  Scenario Outline: A stop and a target act when the price touches them
    Given a long position with stop 95 and target 120
    When the price is <price>
    Then the position <result>

    Examples:
      | price | result                |
      | 95.1  | stays open            |
      | 95    | exits on the stop     |
      | 119.9 | stays open            |
      | 120   | exits on the target   |

  # Source: src-tauri/src/scalping/monitor/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "target_exits_a_short_leg_with_a_buy"
  @FR-SCL-19
  Scenario: A short position buys back at its target
    Given a short position of 130 with stop 110 and target 90
    When the price falls to 90
    Then one buy of 130 goes out

  # Source: src-tauri/src/risk/position.rs
  # Test: src-tauri/tests/it/scalping.rs "trailing_stop_ratchets_persists_pushes_then_exits"
  # Test: src-tauri/src/risk/tests.rs "scalping_trails"
  @FR-SCL-20
  Scenario: A trailing stop follows the price up and never down
    Given a long position from 100 with a trailing step of 5
    When the price rises to 110 and then to 112
    Then the stop moves to 105 and then to 107
    When the price falls to 108
    Then the stop stays at 107
    When the price reaches 107
    Then the position exits

  # Source: src-tauri/src/scalping/monitor/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "the_monitor_follows_the_broker_session"
  @FR-SCL-21
  Scenario: Protection ends with the broker session and the stop is kept
    Given a Live position has a stop
    When the trader signs out of the broker
    Then OpenAlgo stops watching prices for it
    And the saved stop is still there for the next connection

  # Source: src-tauri/src/scalping/monitor/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "concurrent_ticks_send_exactly_one_exit"
  @FR-SCL-22
  Scenario: Many prices at once send one exit
    Given a Live position has a stop at 95
    When 64 prices below 95 arrive at the same moment
    Then one exit order goes to the broker

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "analyzer_toggle_mid_session_does_not_send_a_live_exit_to_the_sandbox"
  @FR-SCL-23
  Scenario: Analyzer mode does not divert a Live exit
    Given a Live position has a stop
    And the trader has switched to analyzer mode
    When the price reaches the stop
    Then the exit goes to the broker
    And the sandbox receives no order

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "a_live_stop_is_not_exited_through_another_accounts_session"
  @FR-SCL-24
  Scenario: A stop does not act in another account
    Given a stop was set while one account was connected
    And another account of the trader is connected now
    When the price reaches the stop
    Then no order goes out and that account's position book is not read
    And the stop stays
    When the first account is connected again and the price is still beyond the stop
    Then the exit goes out

  # Until flat

  # Source: src-tauri/src/scalping/monitor/reconcile.rs
  # Test: src-tauri/tests/it/scalping.rs "stop_loss_exit_keeps_protection_until_it_fills_and_the_leg_is_flat"
  @FR-SCL-25
  Scenario: The stop stays until the exit has filled
    Given a Live position of 65 has reached its stop
    When the broker accepts the exit order
    Then the stop is still kept
    When the order book shows the exit filled and the position book shows zero
    Then the stop is cleared

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "an_exit_rejected_after_acceptance_keeps_the_leg_and_exits_again"
  # Test: src-tauri/tests/it/scalping.rs "a_refused_exit_keeps_the_leg_managed_and_retries_after_cooldown"
  @FR-SCL-26
  Scenario: A rejected exit is sent again
    Given an exit was accepted and then rejected by the exchange
    When more than 3 seconds have passed and the price is still beyond the stop
    Then a new exit for the whole position goes out

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "a_partly_refused_split_exit_retries_only_what_is_not_working"
  @FR-SCL-26
  Scenario: Only the missing part of a split exit is sent again
    Given an exit went out in two orders
    And the first is working and the second, of 195, was refused
    When the price is still beyond the stop 4 seconds later
    Then one order of 195 goes out
    And the exits together never exceed the position

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping.rs "an_empty_position_book_right_after_entry_keeps_protection"
  @FR-SCL-27 @FR-SCL-36
  Scenario: A position the book does not show yet keeps its stop
    Given the trader has just entered and the position book is still empty
    When the price reaches the stop
    Then no order goes out and the stop stays
    And the trader is told once
    When the book shows the position and the price is still beyond the stop
    Then the exit goes out

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping.rs "a_stale_zero_row_right_after_entry_keeps_protection"
  # Test: src-tauri/tests/it/scalping.rs "an_already_flat_leg_is_cleared_without_an_order"
  @FR-SCL-27
  Scenario: A zero in the book must last before it counts
    Given the position book shows zero and no exit was sent
    When the price reaches the stop
    Then the stop stays
    When the book still shows zero more than 30 seconds later
    Then the stop is cleared without an order

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "an_exit_that_cannot_be_saved_is_not_sent"
  # Test: src-tauri/tests/it/scalping.rs "a_split_exit_stops_at_the_first_order_it_cannot_save"
  @FR-SCL-28
  Scenario: An exit that cannot be saved is not sent
    Given OpenAlgo cannot write to its data folder
    When the price reaches a stop
    Then no exit goes out
    And the stop stays and the trader is told

  # Source: src-tauri/src/scalping/monitor/placing.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "an_order_that_cannot_be_saved_is_not_sent"
  @FR-SCL-28
  Scenario: An order of the page that cannot be saved is not sent
    Given OpenAlgo cannot write to its data folder
    When the trader presses the Sell key
    Then nothing is sent to the broker
    And the message says that the order could not be saved and to check the disk

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping/server_stop.rs "the_stop_does_not_sell_what_the_sell_key_is_selling"
  # Test: src-tauri/tests/it/scalping/server_stop.rs "the_stop_sells_when_the_sell_keys_order_was_rejected"
  # Test: src-tauri/tests/it/scalping/server_stop.rs "a_close_after_the_sell_key_sells_the_rest_only"
  # Test: src-tauri/tests/it/scalping/three_orders.rs "three_orders_in_any_order_end_with_the_right_stop"
  @FR-SCL-46
  Scenario: A stop does not sell what the Sell key is selling
    Given a long position of 65 with a stop at 95
    And the trader sold it with the Sell key, and the position book does not show that yet
    When the price falls to 94
    Then the stop sends no exit
    When the broker rejects the Sell after all
    And the price falls to 93
    Then the stop sells the position

  # Source: src-tauri/src/scalping/monitor/reads.rs
  # Source: src/pages/Scalping.tsx
  # Test: src-tauri/tests/it/scalping/read_ahead.rs "an_order_goes_out_at_once_after_the_page_has_read_its_list"
  # Test: src-tauri/tests/it/scalping/read_ahead.rs "the_read_that_settled_an_order_is_good_for_the_next_one"
  # Test: src/pages/Scalping.stops.test.tsx "is read again every 20 seconds while the page is open"
  @FR-SCL-47
  Scenario: A key press does not wait for the broker
    Given the page has read its positions a few seconds ago
    When the trader presses the Buy key
    Then the order is the first thing the broker is asked for
    And what was held before it is what the page read

  # Source: src-tauri/src/scalping/monitor/reads.rs
  # Test: src-tauri/tests/it/scalping/read_ahead.rs "a_read_from_before_an_order_says_nothing_after_it"
  # Test: src-tauri/tests/it/scalping/read_ahead.rs "an_order_from_elsewhere_makes_the_last_read_old"
  @FR-SCL-47
  Scenario: A position read from before an order is not used after it
    Given the page began to read its positions before a Buy
    And the Buy has filled when that read ends
    When the trader presses the Sell key
    Then the position bought counts as held
    And no stop for a short position is set

  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/behind_books.rs "an_unreadable_order_book_does_not_hold_up_the_next_position"
  @FR-SCL-48
  Scenario: The position book settles a Close while the order book cannot be read
    Given a Close was accepted and the order book cannot be read since
    When the position book shows zero for 30 seconds
    And the trader buys the contract again and its stop is hit
    Then the stop sells the new position

  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/dark_books.rs "in_again_soon_after_a_close_can_be_sold_after_half_a_minute"
  # Test: src-tauri/tests/it/scalping/dark_books.rs "in_and_out_in_the_dark_does_not_hold_the_next_position_up"
  @FR-SCL-48
  Scenario: The trader is in again before the position book has settled the Close
    Given a Close was accepted and the order book cannot be read since
    And the trader bought the contract again ten seconds later
    When the trade book shows both orders filled
    Then a Close and the stop sell the new position

  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/proof.rs "out_and_in_that_nothing_proves_sells_nothing_more"
  # Test: src-tauri/tests/it/scalping/proof.rs "of_two_orders_only_the_one_with_its_trade_is_over"
  # Test: src-tauri/tests/it/scalping/three_orders.rs "orders_that_rest_without_an_order_book_are_not_sold_beside"
  @FR-SCL-48
  Scenario: Nothing shows whether the Close and the new entry have filled
    Given a Close was accepted and the order book cannot be read since
    And the trader bought the contract again
    When the position book still shows the position after half a minute
    And the trade book does not show the Close filled
    Then a Close and the stop send nothing
    And the trader is told which order it is and to check it in the broker's app

  # Source: src-tauri/src/services/order_reconciler/trades.rs
  # Test: src-tauri/tests/it/scalping/trade_rows.rs "a_part_is_not_the_whole_order_where_the_rows_name_the_orders_quantity"
  @FR-SCL-48
  Scenario: The trade book names the whole order's quantity beside a part of it
    Given a Close of 130 was accepted, 65 of it have filled and 65 rest at the broker
    And the order book cannot be read since
    And the trader bought 65 of the contract again
    When the trade book lists the 65 with the order's quantity of 130
    Then a Close, F6 and the stop send nothing beside the 65 that rest
    And the trader is told which order it is

  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/dark_books.rs "an_order_that_opens_a_short_in_the_dark_gets_its_stop"
  @FR-SCL-48
  Scenario: A Sell from flat that has not filled yet is not taken for cancelled
    Given the trader's long position is sold and the order book cannot be read
    When the trader sells again, and the position book shows zero for 40 seconds
    And then shows a short position
    Then the short position gets its predefined stop

  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/behind_books.rs "a_close_held_up_by_an_unreadable_order_book_says_so"
  # Test: src-tauri/tests/it/scalping/dark_books.rs "a_stop_that_is_held_back_in_the_dark_says_so"
  @FR-SCL-48
  Scenario: The trader is told which order holds a position up
    Given a Close was accepted and the order book cannot be read since
    When the position book still shows the position after half a minute
    Then the trader is told once which order it is and to check it in the broker's app
    And another Close sends nothing and says that the order book cannot be read

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping.rs "a_restart_while_an_exit_is_pending_sends_no_second_exit"
  # Test: src-tauri/tests/it/scalping.rs "quitting_while_an_exit_is_in_flight_never_sends_it_again"
  @FR-SCL-29
  Scenario: A restart does not send the exit twice
    Given an exit order is at the broker
    When OpenAlgo is closed and opened again
    And the price is still beyond the stop
    Then no second exit goes out
    When the order book shows the exit filled and the position is flat
    Then the stop is cleared

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping.rs "an_unreadable_stored_exit_attempt_fails_closed"
  @FR-SCL-29 @FR-SCL-36
  Scenario: Saved exit orders that cannot be read stop further exits
    Given the exit orders saved for a stop cannot be read back
    When the price reaches the stop
    Then no exit goes out
    And the trader is told once that they could not be read back

  # Source: src-tauri/src/scalping/monitor/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "exit_orders_from_an_earlier_session_are_ended_on_start"
  @FR-SCL-30
  Scenario: Yesterday's exit order does not block today's stop
    Given an exit went out yesterday and OpenAlgo was closed overnight
    When OpenAlgo opens today and the price is beyond the stop
    Then the old exit is treated as ended
    And a new exit goes out

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "an_edit_during_an_exit_keeps_the_new_stop"
  # Test: src-tauri/tests/it/scalping.rs "delete_and_re_add_during_an_exit_sends_exactly_one_exit"
  @FR-SCL-31
  Scenario: A stop moved at the last moment is obeyed
    Given the price has reached a stop at 95 and the exit is being prepared
    When the trader moves the stop to 90
    Then no exit goes out for the old stop
    And the stop at 90 is kept

  # Source: src-tauri/src/scalping/monitor/exits.rs
  # Test: src-tauri/tests/it/scalping.rs "an_exit_needing_more_than_100_orders_is_refused_and_the_stop_stays"
  @FR-SCL-32 @FR-SCL-36
  Scenario: An absurdly large exit is refused
    Given the position book shows a quantity that would need 101 exit orders
    When the price reaches the stop
    Then no order goes out and the stop stays
    And the trader is told once why

  # Unclear answers

  # Source: src-tauri/src/scalping/monitor/placing.rs
  # Source: src-tauri/src/scalping/unconfirmed.rs
  # Test: src-tauri/tests/it/scalping.rs "an_unconfirmed_entry_is_not_sent_again_until_the_book_settles_it"
  # Test: src-tauri/tests/it/scalping.rs "an_unconfirmed_order_of_an_earlier_version_is_settled"
  @FR-SCL-33
  Scenario: An entry without an answer is not sent twice
    Given an entry reached the broker and its answer was lost
    When the trader clicks again for the same contract
    Then the order is refused because the last one was not confirmed
    When the order book shows the first entry
    Then it joins the scalping list
    And the contract can be traded again

  # Source: src-tauri/src/scalping/monitor/reconcile.rs
  # Test: src-tauri/tests/it/scalping.rs "an_uncertain_scalping_exit_is_not_sent_again_until_the_book_settles_it"
  @FR-SCL-33
  Scenario: An exit without an answer is settled from the order book
    Given an exit was sent and its answer was lost
    When the price goes on falling
    Then no second exit goes out
    When the order book shows an exit filled for that contract and the position is flat
    Then the stop is cleared

  # Source: src-tauri/src/scalping/monitor/reconcile.rs
  # Source: src-tauri/src/services/order_reconciler/seen.rs
  # Test: src-tauri/tests/it/scalping/same_size.rs "a_lost_sell_is_not_an_earlier_one_of_the_same_size"
  # Test: src-tauri/tests/it/scalping/same_size.rs "a_lost_sell_that_shows_a_read_later_is_not_sold_beside"
  # Test: src-tauri/tests/it/scalping/same_size.rs "an_order_seen_before_the_key_was_pressed_is_not_the_lost_one"
  @FR-SCL-51
  Scenario: A lost answer is not taken for an earlier order of the same size
    Given the trader sold 65, bought 65 and sold 65 again within a minute
    And the answer to the last sell was lost
    When the order book shows only the first sell
    Then the last one still counts as not confirmed
    And the stop sells nothing beside it until it is settled

  # Source: src-tauri/src/scalping/monitor/telling.rs
  # Test: src-tauri/tests/it/scalping/dark_books.rs "a_lost_sell_that_holds_the_stop_back_in_the_dark_is_told"
  @FR-SCL-52
  Scenario: A Sell without an answer that holds the stop back is told
    Given the trader sold a long position with the key and the answer was lost
    And the order book cannot be read
    When 10 seconds have passed, or the price reaches the stop
    Then the trader is told that the stop sends nothing beside that order
    And the order is on the Health page

  # Source: src-tauri/src/scalping/monitor/closing.rs
  # Test: src-tauri/tests/it/scalping/unfinished.rs "a_close_sends_what_a_sell_without_an_answer_leaves"
  # Test: src-tauri/tests/it/scalping/unfinished.rs "the_part_of_a_close_that_was_never_sent_can_be_closed"
  @FR-SCL-53
  Scenario: A Close sends what an order without an answer leaves
    Given a long position of 130 and a Sell of 65 whose answer was lost
    When the trader presses Close
    Then 65 are sold, and the message says that the other 65 may be closed already
    When the trader presses Close again
    Then nothing is sent, and the message names the order and the way out

  # Source: src-tauri/src/scalping/monitor/unfinished.rs
  # Test: src-tauri/tests/it/scalping/unfinished.rs "an_order_without_an_answer_is_told_of_again"
  # Test: src-tauri/tests/it/scalping/unfinished.rs "an_order_without_an_answer_whose_position_is_gone_is_said_to_be"
  @FR-SCL-54
  Scenario: An order without an answer is told of again
    Given an order that may have closed a position has no answer
    When 5 minutes have passed, and again after 15
    Then the trader is told that the position still shows open
    But when the position book shows it closed, the trader is told that once

  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Source: src-tauri/src/scalping/monitor/telling.rs
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_on_a_position_not_known"
  # Test: src-tauri/tests/it/scalping/one_answer.rs "a_stop_behind_a_sell_on_a_position_not_known_says_so"
  # Test: src-tauri/tests/it/scalping/one_answer.rs "a_new_position_behind_an_order_nobody_can_see_is_told_anew"
  # Test: src-tauri/tests/it/scalping/one_answer.rs "a_message_says_what_the_stop_still_protects"
  @FR-SCL-55
  Scenario: A stop that waits says so when the position before was not known
    Given a long position of 65 with a stop at 95
    And the position book was too slow when the trader sold it with the Sell key
    And that order rests at the broker
    When the price falls to 94
    Then the stop sends nothing
    And the row says On hold, and the trader is told which order the stop waits for

  # Source: src-tauri/src/scalping/monitor/unfinished.rs
  # Source: src/components/scalping/StopNote.tsx
  # Test: src-tauri/tests/it/scalping/unfinished.rs "an_exit_that_is_refused_is_on_the_row_until_one_fills"
  # Test: src-tauri/tests/it/scalping/unfinished.rs "an_exit_that_was_sent_again_says_that_it_waits_for_its_fill"
  # Test: src/pages/Scalping.stops.test.tsx "says of an exit that has not got through (%s)"
  @FR-SCL-56
  Scenario: The row says that an exit was refused
    Given the broker refuses the exit of a stop for want of margin
    When the trader opens the Scalping page on another device
    Then the row says Trying again, with the broker's reason
    When the exit is sent again and has not filled yet
    Then the row says that too
    When an exit fills
    Then the row says it no longer

  # Source: src-tauri/src/scalping/monitor/unfinished.rs
  # Test: src-tauri/tests/it/scalping/unfinished.rs "a_stop_removed_or_changed_during_its_only_order_says_it_had_fired"
  @FR-SCL-57
  Scenario: A stop removed during its exit says that it had fired
    Given a stop was hit and its only order is on its way
    When the trader removes the stop
    Then the trader is told that it had already fired, and how much was sent

  # Source: src-tauri/src/scalping/monitor/rest.rs
  # Test: src-tauri/tests/it/scalping/last_word.rs "a_rest_the_stop_does_not_protect_any_more_is_told"
  # Test: src-tauri/tests/it/scalping/last_word.rs "a_rest_beside_a_sell_that_rests_is_told_when_it_falls_to_nothing"
  # Test: src-tauri/tests/it/scalping/last_word.rs "a_rest_the_stop_protects_again_is_told"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_without_an_order_book"
  @FR-SCL-58
  Scenario: A stop that does not protect the rest any more says so
    Given a long position of 260 with a stop, and a Sell of 130 whose answer was lost
    And the order book cannot be read
    And the trader was told that the stop still protects the other 130
    When the position book shows 130 for 10 seconds
    Then the trader is told that nothing more is sent for this position
    And what to do in the broker's app

  # Source: src-tauri/src/scalping/monitor/held_orders.rs
  # Test: src-tauri/tests/it/scalping/true_words.rs "an_order_that_two_in_the_book_fit_says_what_the_stop_sends"
  # Test: src-tauri/tests/it/scalping/true_words.rs "what_was_said_beside_an_unclear_buy_changes_with_a_close"
  # Test: src-tauri/tests/it/scalping/true_words.rs "an_order_that_is_not_in_the_book_says_what_the_stop_sends"
  # Test: src-tauri/tests/it/scalping/true_words.rs "an_exit_whose_cancel_was_refused_says_what_the_stop_sends"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_with_two_orders_that_one_without_an_answer_could_be"
  @FR-SCL-59
  Scenario Outline: An order that two in the order book could be says what the stop sends
    Given a long position of <held> with a stop
    And the trader pressed <key> for <quantity>, whose answer was lost
    When the order book shows two orders that could be it
    Then the trader is told, and the Health page says, that <protection>
    When the price reaches the stop
    Then the stop sells <sold>

    Examples:
      | held | key  | quantity | protection                               | sold |
      | 130  | Buy  | 65       | the stop still protects the position     | 130  |
      | 260  | Sell | 130      | the stop still protects the other 130    | 130  |
      | 130  | Sell | 130      | nothing more is sent for this position   | 0    |

  # Source: src-tauri/src/scalping/monitor/rest.rs
  # Test: src-tauri/tests/it/scalping/other_side.rs "a_position_that_a_lost_sell_turned_is_not_said_to_be_gone"
  # Test: src-tauri/tests/it/scalping/other_side.rs "a_position_that_turns_after_it_was_told_of_is_told_again"
  # Test: src-tauri/tests/it/scalping/other_side.rs "a_position_that_opens_after_none_was_told_of_is_told"
  # Test: src-tauri/tests/it/scalping/other_side.rs "a_stop_is_not_said_to_protect_a_position_that_is_gone"
  @FR-SCL-61
  Scenario: A lost Sell that turned the position is not told as a closed one
    Given a long position of 65 without a stop
    And the trader pressed Sell for 130, whose answer was lost
    When the position book shows 65 short
    Then the trader is told, and the Health page says, that the position book shows 65 short
    And that no stop here protects it, and that a Close still closes all that is open

  # Source: src-tauri/src/scalping/monitor/rest.rs
  # Test: src-tauri/tests/it/scalping/other_side.rs "a_close_is_not_promised_while_nobody_knows_what_is_held"
  @FR-SCL-61
  Scenario: Nothing is promised while nobody knows what is held
    Given the position book could not be read when the trader pressed Sell
    And the answer to that Sell was lost
    When the position book still cannot be read
    Then the trader is told that OpenAlgo does not know what they hold in this contract
    And no message says what a Close sends

  # Source: src-tauri/src/scalping/monitor/idle.rs
  # Test: src-tauri/tests/it/scalping/no_prices.rs "a_stop_without_prices_is_not_said_to_protect_the_rest"
  # Test: src-tauri/tests/it/scalping/no_prices.rs "what_was_said_of_a_stop_follows_its_prices"
  # Test: src-tauri/tests/it/scalping/no_prices.rs "a_stop_of_another_session_is_not_said_to_protect"
  # Test: src-tauri/tests/it/scalping/no_prices.rs "a_stop_is_not_said_to_protect_while_the_position_book_cannot_be_read"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_while_no_prices_come_for_a_minute"
  @FR-SCL-62
  Scenario: A stop without prices is not said to protect the rest
    Given a long position of 260 with a stop, and a Sell of 130 whose answer was lost
    And no prices reach OpenAlgo for the contract
    Then the message, the row and the Health page say that the stop sends nothing until prices come
    When the prices are back for 10 seconds
    Then the trader is told that the stop still protects the other 130

  # Source: src-tauri/src/scalping/monitor/guard.rs
  # Source: src/components/scalping/StopNote.tsx
  # Test: src-tauri/tests/it/scalping/only_a_target.rs "a_target_alone_is_not_said_to_protect_the_rest"
  # Test: src-tauri/tests/it/scalping/only_a_target.rs "a_target_alone_is_not_said_to_protect_beside_an_order_that_adds"
  # Test: src-tauri/tests/it/scalping/only_a_target.rs "without_prices_it_says_what_sends_nothing"
  # Test: src-tauri/tests/it/scalping/only_a_target.rs "with_both_the_one_that_is_reached_is_named"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_with_only_a_target"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_with_a_stop_and_a_target"
  # Test: src/components/scalping/StopNote.test.tsx "%s, stop-loss %s, target %s"
  @FR-SCL-62
  Scenario: A target alone is not said to protect the position
    Given a long position of 260 with a target and no stop-loss, and a Sell of 130 whose answer was lost
    Then the message, the row, the Health page and the reminders say that only a target is set
    And that the target still closes the other 130 when it is reached
    When the price falls, however far
    Then no exit is sent
    When the price reaches the target
    Then the trader is told that the target was reached, and 130 are sold

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_target_that_is_no_price_is_told_and_nothing_is_saved"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "the_stop_beside_such_a_target_is_set_and_the_target_is_told"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "such_a_target_leaves_the_one_that_is_there"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_stop_that_is_no_price_is_told_with_its_target"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_level_is_said_with_the_decimals_of_its_row"
  # Test: src-tauri/src/scalping/monitor/predefined.rs "a_level_that_is_no_price_is_said_and_never_none"
  @FR-SCL-72
  Scenario: A predefined target that is no price is told, and not saved
    Given a predefined target of 10 points
    When the trader sells 65 at 8
    Then nothing is saved, and the trader is told that the target is not set, and why
    When a predefined stop-loss of 5 points is ticked beside it
    Then the stop-loss is set at 13.00, and the trader is told that only the target is not set
    And a target that was on the position already stays as it is

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_stop_alone_leaves_the_target_that_is_there"
  @FR-SCL-72
  Scenario: A predefined stop-loss alone leaves the target of the position
    Given a short position of 65 with a stop-loss and a target
    When the trader sells 65 more with only a predefined stop-loss
    Then the stop-loss is the new one, and the target stays
    When an order turns the position round instead
    Then the target of the other side is not taken over

  # Source: src-tauri/src/scalping/monitor/predefined.rs
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "an_order_from_flat_writes_the_whole_row"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "an_order_from_the_other_side_writes_the_whole_row"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "beside_a_target_that_is_no_price_no_older_level_stays"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "the_levels_of_an_order_that_is_filling_stay_beside_the_next_one"
  @FR-SCL-72
  Scenario: An order with a level that opens a position leaves nothing of what was set before
    Given nothing is held, and a stop-loss from an earlier position is still set
    When the trader sells 65 with only a predefined target
    Then only that target is set
    When the trader sells 65 more with only a predefined stop-loss
    Then the new stop-loss stands beside that target

  # Source: src-tauri/src/scalping/monitor/leftover.rs
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "no_level_from_before_two_turns_is_on_the_new_position"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "an_old_level_the_price_is_beyond_goes_before_the_second_turn"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "the_trader_is_told_that_the_old_stop_was_removed"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "an_old_stop_that_cannot_be_removed_holds_no_way_out_back"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "turned_again_and_again_the_row_is_what_the_last_orders_brought"
  @FR-SCL-73
  Scenario Outline: A position that turned twice has no stop of the first one
    Given a short position of 65 with a stop-loss at 112 and a target at 86
    And the trader bought 130 with nothing ticked, so that 65 are long
    When the trader sells 130 with <ticked>
    Then the old stop-loss and the old target are removed before the order goes out, and the trader is told
    And the new short position has <set>

    Examples:
      | ticked                      | set                  |
      | only a predefined stop-loss | that stop-loss alone |
      | only a predefined target    | that target alone    |
      | nothing                     | neither              |

  # Source: src-tauri/src/scalping/monitor/leftover.rs
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "a_late_or_lost_position_book_removes_no_stop_that_is_right"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "a_book_that_does_not_say_removes_no_stop"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "a_late_or_lost_position_book_keeps_no_old_level"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "turned_beside_a_late_position_book_no_older_level_comes_back"
  @FR-SCL-73
  Scenario: A late position book takes no stop away that is right
    Given the trader turned 65 long into 65 short with a predefined stop-loss, which is set
    And the position book still shows 65 long
    When the trader sells 65 more
    Then the stop-loss stays

  # Source: src-tauri/src/scalping/monitor/leftover.rs
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "an_order_waits_while_the_book_shows_the_side_before_the_last_two_orders"
  @FR-SCL-73
  Scenario: An order waits while the position book is two orders behind
    Given the trader turned 65 long into 65 short with a predefined stop-loss, and closed the 65 short
    And the position book still shows 65 long, and the price is beyond that stop-loss
    When the trader sells 65 with nothing ticked
    Then nothing is sent, and the trader is asked to try again in a few seconds
    When the position book shows that nothing is held
    Then the stop-loss is removed, and the next Sell is sent

  # Source: src-tauri/src/scalping/monitor/leftover.rs
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "a_part_that_is_certain_on_the_other_side_takes_the_old_stop_away"
  # Test: src-tauri/tests/it/scalping/turned_twice.rs "a_part_that_is_certain_on_its_own_side_keeps_the_stop"
  @FR-SCL-73
  Scenario Outline: A certain part of a position at Samco decides about an old stop
    Given a stop-loss for a short position, and Samco's lists show at least 65 <side> for certain
    When the trader sells 130 with nothing ticked
    Then the old stop-loss <stop>

    Examples:
      | side  | stop                                               |
      | long  | is removed before the order, and the trader is told |
      | short | stays                                              |

  # Source: src/components/scalping/SetSLDialog.tsx
  # Test: src/components/scalping/SetSLDialog.test.tsx "is saved for the side that is held: %s"
  # Test: src/components/scalping/SetSLDialog.test.tsx "is refused once the price has passed it, on %s"
  # Test: src/components/scalping/SetSLDialog.test.tsx "says before Save that it takes the stop-loss away"
  # Test: src-tauri/tests/it/scalping/only_a_target.rs "a_target_alone_is_taken_whatever_the_row_was"
  @FR-SCL-74
  Scenario: A target alone is set on a position with nothing set
    Given a long position of 65 at 100 with neither a stop-loss nor a target
    When the trader enters a target of 110, leaves the stop-loss empty and saves
    Then the target is set, and nothing is sold until the price reaches it
    When the row is one for a short position instead
    Then the target is set for the long position, and nothing of the old row stays

  # Source: src-tauri/src/scalping/monitor/guard.rs
  # Source: src/components/scalping/StopNote.tsx
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_row_with_neither_level_is_not_said_to_have_one"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_row_with_neither_level_is_for_no_side"
  # Test: src-tauri/tests/it/scalping/no_such_price.rs "a_row_with_neither_level_needs_no_prices"
  # Test: src-tauri/src/scalping/monitor/sequence_tests.rs "every_sequence_with_neither_level_on_the_row"
  # Test: src/lib/scalpingRows.test.ts "says that nothing is set on %s"
  # Test: src/components/scalping/StopNote.test.tsx "that nothing is set, and what follows from it"
  # Test: src/components/scalping/SetSLDialog.test.tsx "does not say that a target is set when none is, on %s"
  @FR-SCL-62
  Scenario: A row with neither level is a position without a stop
    Given a position of 260 whose row has no stop-loss and no target, and an order of 130 whose answer was lost
    Then the message, the Health page and the reminders say that a Close still sends the other 130
    And none of them speaks of a stop or a target
    And the row says that nothing is set

  # Source: src/lib/scalpingRows.ts
  # Test: src/lib/scalpingRows.test.ts "says beside it that no prices come: %s"
  # Test: src/pages/Scalping.stops.test.tsx "says Not watched beside Needs you while no price reaches the stop"
  @FR-SCL-62
  Scenario: Needs you does not hide Not watched
    Given a stop whose exit needs the trader, and whose contract gets no prices
    Then the row says "Needs you" and "Not watched"

  # Source: src-tauri/src/scalping/unconfirmed.rs
  # Source: src-tauri/src/scalping/monitor/blind.rs
  # Test: src-tauri/tests/it/scalping/true_words.rs "who_closes_the_position_at_the_broker_is_told_to_remove_the_stop_first"
  @FR-SCL-60
  Scenario: Who closes a position at the broker removes its stop first
    Given a long position with a stop, and a Sell whose answer was lost
    And the order book cannot be read
    When the trader is told to check the order in the broker's app
    Then the message says to remove the stop in OpenAlgo first

  # Source: src-tauri/src/brokers/common/mapping.rs
  # Source: src-tauri/src/scalping/monitor/attempt.rs
  # Test: src-tauri/tests/it/scalping/carried.rs "a_stop_sells_a_position_that_the_broker_shows_as_cnc"
  # Test: src-tauri/tests/it/scalping/carried.rs "a_close_and_the_stop_sell_a_carried_position_once"
  # Test: src-tauri/tests/it/scalping/carried.rs "close_all_closes_a_position_that_the_broker_shows_as_cnc"
  # Test: src/pages/Scalping.stops.test.tsx "is listed as the NRML one, with its stop, its quantity and its Close"
  @FR-SCL-63
  Scenario: A carried position that the broker shows as CNC
    Given the trader holds 65 of an NFO option bought as NRML at Nubra, with a stop at 95
    And Nubra's position book shows it under CNC
    Then the Positions tab lists it with its stop and Close
    When the price falls to 94
    Then the stop sells 65 once
    And the stop goes when the position book shows the position flat

  # Source: src-tauri/src/brokers/common/mapping.rs
  # Test: src-tauri/tests/it/scalping/carried.rs "an_intraday_position_is_not_the_carried_one"
  # Test: src/pages/Scalping.stops.test.tsx "is not the intraday position of the same contract"
  @FR-SCL-63
  Scenario: An intraday position is not the carried one
    Given a stop on an NRML position in an NFO option
    And the position book shows only an MIS position in that option
    When the price reaches the stop
    Then the MIS position is not sold
    And the stop stays and the trader is told

  # Source: src-tauri/src/scalping/monitor/one_product.rs
  # Source: src-tauri/src/scalping/service/orders.rs
  # Source: src/pages/Scalping.tsx
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_intraday_order_is_refused_before_anything_is_sent"
  # Test: src-tauri/tests/it/scalping/one_product.rs "analyzer_mode_still_takes_an_intraday_order"
  # Test: src/pages/Scalping.stops.test.tsx "is offered NRML only"
  # Test: src/pages/Scalping.stops.test.tsx "gets NRML in Live although MIS was chosen in Analyzer"
  @FR-SCL-64
  Scenario: A broker without MIS on F&O
    Given the trader is signed in to Motilal Oswal in Live mode
    Then Product Type offers NRML only for an NFO option
    When an order with MIS reaches OpenAlgo all the same
    Then it is refused and nothing is sent
    And the message says to choose NRML

  # Source: src-tauri/src/scalping/monitor/one_product.rs
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_old_stop_on_mis_is_removed_and_told_of"
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_old_stop_on_mis_leaves_the_one_on_nrml"
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_old_target_on_mis_is_told_of_as_a_target"
  # Test: src-tauri/tests/it/scalping/one_product.rs "a_stop_of_another_session_stays"
  @FR-SCL-64
  Scenario: A stop that an earlier version saved on MIS there
    Given a Live stop on MIS in an NFO option, saved at Motilal Oswal
    When the trader signs in to Motilal Oswal
    Then the stop is removed and nothing is sent
    And the trader is told its prices, and to set one on the NRML position

  # Source: src-tauri/src/brokers/motilal/mapping.rs
  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/scalping/one_product.rs "a_close_under_either_product_and_the_stop_sell_once"
  # Test: src-tauri/tests/it/scalping/one_product.rs "close_all_closes_the_one_position_once"
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_intraday_entry_whose_position_is_shown_is_not_released"
  # Test: src-tauri/tests/it/scalping/one_product.rs "an_intraday_entry_is_found_in_the_order_book"
  # Test: src-tauri/tests/it/scalping/one_product.rs "the_stop_of_a_run_finds_its_intraday_position"
  @FR-SCL-64
  Scenario: MIS names the one position that is there
    Given Motilal Oswal shows 65 of an NFO option as NRML
    When a Close, a strategy's order without an answer or the Stop of a run names MIS
    Then it finds those 65
    And no second order is sent for them

  # Source: src-tauri/src/scalping/unconfirmed.rs
  # Test: src-tauri/tests/it/scalping.rs "a_held_page_order_is_released_only_by_the_traders_not_placed"
  # Test: src-tauri/tests/it/scalping.rs "a_live_unconfirmed_exit_absent_from_the_book_is_held_for_the_trader"
  @FR-SCL-34
  Scenario: Only the trader releases an order the broker never shows
    Given a Live order was not confirmed and the order book never shows it
    When a long time has passed
    Then the order is listed on the Health page and the contract is still refused
    When the trader checks the broker and marks it not placed
    Then the contract can be traded again

  # Source: src-tauri/src/scalping/service/mod.rs
  # Source: src/components/scalping/StopsUnavailable.tsx
  # Test: src-tauri/tests/it/scalping.rs "an_unreadable_stop_list_is_unavailable_not_empty"
  # Test: src/components/scalping/StopsUnavailable.test.tsx "says the stops shown may be out of date when the list could not be read"
  @FR-SCL-35
  Scenario: Stops that cannot be read are not shown as none
    Given a position has a stop that OpenAlgo is watching
    When the saved stops cannot be read
    Then the page says the stops shown may be out of date
    And the stop goes on as before

  # Source: src/hooks/useTrailingSL.ts
  # Test: src/hooks/useTrailingSL.ack.test.ts "never shows one mode's stops in the other, not even when the read after the switch fails"
  @FR-SCL-35
  Scenario: A sandbox stop is never shown on a Live position
    Given a position in analyzer mode has a stop
    When the trader switches to Live mode and the saved stops cannot be read
    Then the page shows no stop from analyzer mode
    And it says the saved stops could not be read

  # Source: src-tauri/src/scalping/monitor/consumer.rs
  # Test: src-tauri/tests/it/scalping.rs "a_sync_that_cannot_read_the_stops_tries_again_and_tells_the_trader"
  @FR-SCL-35 @FR-SCL-36
  Scenario: Reading the stops is tried again until it works
    Given the saved stops cannot be read when a broker connects
    When three reads in a row have failed
    Then the trader is told once that recent stops may not be watched
    When the stops can be read again
    Then they are watched without being saved again

  # Source: src-tauri/src/services/broker_switch.rs
  # Test: src-tauri/src/server/tests/broker_config.rs "switch_row1_running_live_automation_refuses_the_switch_and_names_it"
  @FR-SCL-37
  Scenario: The broker cannot be switched away from positions with a stop or target
    Given 1 Live position has a scalping stop or target
    When the trader switches to another broker
    Then the switch is refused, and the message says that 1 position has a scalping stop or target
    And the connected broker stays connected

  # Source: src-tauri/src/services/update/warning.rs
  # Test: src-tauri/src/services/update/warning.rs "a_live_warning_names_every_item_in_a_traders_words"
  @FR-SCL-38
  Scenario: Closing OpenAlgo warns about positions with a stop or target
    Given 1 Live position has a scalping stop or target
    When the trader is about to close OpenAlgo
    Then a warning says that they are not checked until it opens again
