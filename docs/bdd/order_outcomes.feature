Feature: What became of an order
  A broker's answer can be lost on the way back. OpenAlgo then says that the order
  may have been placed, never sends it again by itself, and finds out from the
  broker's order book.

  Background:
    Given a trader signed in to OpenAlgo in Live mode with a broker connected

  # ------------------------------------------------------ three outcomes

  # Source: src-tauri/src/brokers/common/outcome.rs
  # Test: src-tauri/tests/it/broker_order_outcomes.rs "zerodha_lost_answers_are_uncertain"
  @FR-ORD-17
  Scenario Outline: The broker's answer decides the outcome
    When an order is sent and the broker's answer is <answer>
    Then the outcome is <outcome>

    Examples:
      | answer                                  | outcome   |
      | an order id                             | accepted  |
      | a readable refusal, such as no margin   | refused   |
      | a server error                          | uncertain |
      | cut off in the middle                   | uncertain |
      | a success without an order id           | uncertain |

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/order_unanswered.rs "an_unanswered_order_says_it_may_have_been_placed"
  # Test: src-tauri/tests/it/api_v1_events.rs "the_placement_wire_is_the_webs_and_a_lost_answer_is_unconfirmed_not_failed"
  @FR-ORD-18
  Scenario: The connection drops after the order was sent
    When the connection to the broker drops after an order was sent
    Then the client is answered with status 502
    And the message says the order may have been placed and to check the order book before placing it again
    And the pages are told the order is unconfirmed, not that it failed

  # Source: src-tauri/src/brokers/common/outcome.rs
  # Test: src-tauri/tests/it/order_unanswered.rs "an_order_that_never_left_still_fails_plainly"
  # Test: src-tauri/tests/it/broker_order_outcomes.rs "angel_a_connection_that_never_opened_is_a_refusal"
  @FR-ORD-19
  Scenario: The order never left this computer
    When no connection to the broker can be opened
    Then the order fails plainly
    And the message does not say it may have been placed

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "a_split_stops_after_a_chunk_with_no_definite_answer"
  # Test: src-tauri/tests/it/options_uncertainty.rs "an_options_split_holds_after_a_lost_first_middle_or_last_chunk"
  @FR-ORD-20
  Scenario: A split stops when one of its orders has no answer
    Given an order split into three
    When the answer to the first one is lost
    Then the second and the third are not sent
    And the reply marks them "Not sent" and the first as possibly placed

  # Source: src-tauri/src/services/batch_order_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "basket_and_close_all_carry_a_lost_answer_as_unknown"
  # Test: src-tauri/tests/it/options_uncertainty.rs "a_multi_leg_order_with_a_lost_leg_says_it_may_have_been_placed"
  @FR-ORD-18
  Scenario: One leg of a basket has no answer
    When the answer to one leg of a basket or of an options multi-order is lost
    Then that leg's result says it may have been placed
    And the other legs keep their own results

  # ------------------------------------------------------- never twice

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_uncertain_exit_is_never_sent_again_while_the_stop_keeps_breaching"
  @FR-ORD-21
  Scenario: A stop that keeps being hit sends one exit
    Given a Live strategy's stop was hit and the answer to its exit was lost
    When more prices beyond the stop arrive
    Then no second exit is sent
    And the leg stays open and unconfirmed

  # Source: src-tauri/src/scalping/unconfirmed.rs
  # Test: src-tauri/tests/it/scalping.rs "an_unconfirmed_entry_is_not_sent_again_until_the_book_settles_it"
  @FR-ORD-21
  Scenario: A scalping entry with no answer is not repeated
    Given the answer to an entry on the Scalping page was lost
    When the trader presses the same button again
    Then no second order is sent until the order book has settled the first

  # Source: src-tauri/src/trading/runner/identity.rs
  # Test: src-tauri/tests/it/order_identity.rs "a_batch_sent_again_never_places_a_second_entry"
  # Test: src-tauri/tests/it/order_identity.rs "a_batch_sent_again_while_the_first_is_at_the_broker_places_once"
  @FR-ORD-21
  Scenario: A script's order sent twice is placed once
    Given an OpenScript run sent an order and did not hear back
    When it sends the same order again
    Then it gets the result of the first one
    And the broker has received one order

  # ------------------------------------------------------- reconciler

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "the_book_settles_an_uncertain_exit_once_and_the_leg_closes"
  @FR-ORD-22
  Scenario: The order book settles an uncertain exit
    Given an uncertain exit
    When the broker's order book shows it filled
    Then the leg is closed at that fill, once

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_tag_finds_exactly_its_order"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "tags_follow_the_broker_capability_not_the_rows"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "the_order_shape_must_match"
  @FR-ORD-22
  Scenario: How an order is recognised
    Given an uncertain order at a broker that reports order tags, such as Zerodha
    Then it is recognised by its tag alone
    But at a broker that does not report tags
    Then the symbol, side, quantity, product and prices must all match

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/src/services/order_reconciler/mod.rs "without_a_tag_owned_and_older_orders_are_never_taken"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_row_with_an_unreadable_time_is_never_taken"
  @FR-ORD-22
  Scenario: Two orders fit, so neither is taken
    Given an uncertain order at a broker that does not report tags
    When the order book holds two orders that fit it
    Then neither is taken as the lost one
    And the order stays unconfirmed

  # Source: src-tauri/src/brokers/families/xts/lost_orders.rs
  # Test: src-tauri/tests/it/broker_xts_lost_orders.rs "a_member_that_returns_no_tag_has_the_order_found_by_its_details"
  # Test: src-tauri/tests/it/broker_xts_lost_orders.rs "the_same_order_placed_by_hand_is_not_taken_for_it"
  # Test: src-tauri/tests/it/broker_xts_lost_orders.rs "an_equal_order_that_was_answered_is_not_taken_for_it"
  # Test: src-tauri/tests/it/broker_xts_lost_orders.rs "a_rejected_row_is_not_taken_for_a_retry"
  # Test: src-tauri/tests/it/trading_runner/lost_at_xts.rs "a_lost_chunk_of_a_split_exit_is_found"
  # Test: src-tauri/tests/it/trading_runner/lost_at_xts.rs "a_lost_approved_order_is_found"
  # Test: src-tauri/tests/it/trading_runner/lost_at_xts.rs "a_second_lost_chunk_within_the_minute_is_found_too"
  @FR-ORD-22 @FR-ORD-25
  Scenario: An XTS broker that leaves the tag out
    Given an uncertain order at an XTS broker whose order book shows no tags
    When the book has one order through the API with its details from the same minute
    Then that order is recognised, and "Not placed" is refused
    But an order the trader placed by hand is not taken for it
    And neither is an equal order of the same basket, or a rejected one
    And one chunk of a split exit, or an order approved in the Action Center, is recognised the same way

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "a_lost_answer_has_the_order_book_read_at_once"
  # Test: src-tauri/tests/it/strategy/order_facts.rs "a_lost_fill_is_applied_once_and_health_shows_the_gap_until_then"
  @FR-ORD-23
  Scenario: While order updates may be missing, entries wait and exits go
    Given order updates from the broker may have been lost
    When a Live strategy is started
    Then its entry is refused until the order book has been read again
    But a stop that is hit still sends its exit
    And the Health page shows the gap until then

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/src/services/order_reconciler/mod.rs "live_absence_holds_and_sandbox_absence_releases"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_held_live_exit_is_listed_on_the_health_page_and_released_by_the_trader"
  @FR-ORD-24 @FR-ORD-25
  Scenario: The books never show the order
    Given an uncertain Live exit that the broker's books do not show
    Then it is not sent again and the trader is alerted once
    And the Health page lists it under Unconfirmed Orders
    When the trader checks with the broker and marks it "not placed"
    Then the strategy can exit that leg again

  # Source: src-tauri/src/services/order_reconciler/held.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "not_placed_is_refused_while_the_books_show_the_order"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_row_with_an_unreadable_time_may_be_the_order"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_tagged_row_that_ended_without_a_fill_does_not_keep_an_order_held"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "an_order_whose_cancel_was_refused_keeps_an_order_held"
  @FR-ORD-25
  Scenario: "Not placed" is refused while the order is in the books
    Given an unconfirmed Live order
    And the broker's order book or trade book shows such an order
    When the trader marks it "not placed"
    Then the request is refused and the order stays held
    And so it is when OpenAlgo cannot read the time of that order in the book
    But a similar order that shows a tag and was rejected, cancelled or expired before any of it filled is no reason to refuse

  # Source: src-tauri/src/services/order_reconciler/held.rs
  # Test: src-tauri/tests/it/scalping.rs "not_placed_is_refused_until_the_exit_is_answered"
  # Test: src-tauri/tests/it/scalping.rs "an_exit_whose_task_ended_can_be_marked_as_not_placed"
  # Test: src-tauri/tests/it/trading_runner/on_its_way.rs "not_placed_is_refused_until_the_approved_order_is_answered"
  @FR-ORD-25
  Scenario: "Not placed" is refused while the broker's answer is awaited
    Given a Live order that has been held for the trader because no order book shows it
    And the broker has not answered its request yet
    When the trader marks it "not placed"
    Then the request is refused and the order stays held, as it may still be placed
    And the trader can mark it once the request has ended without a definite answer

  # Source: src-tauri/src/services/order_reconciler/matching.rs
  # Test: src-tauri/tests/it/scalping.rs "an_order_that_lost_its_tag_is_not_marked_as_not_placed_while_a_row_fits"
  # Test: src-tauri/tests/it/broker_xts_lost_orders.rs "a_row_without_its_tag_at_5paisa_keeps_the_order_with_the_trader"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_row_may_be_an_order_whatever_tag_it_shows_unless_the_orders_own_is_known"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_held_order_takes_the_tag_that_came_after_it_was_held"
  @FR-ORD-25
  Scenario: The tag does not say whether a book row is the order
    Given an unconfirmed Live order at a broker whose order book shows tags
    And either the app stopped before it kept the order's tag, or a row in the book shows no tag
    When that row has the order's details
    Then OpenAlgo does not take it for the order
    And "Not placed" is refused while the row is there
    But an order whose tag came with a late answer is told from the others by it

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_working_lookalike_in_the_book_blocks_the_automatic_release"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_live_release_compares_with_the_position_before_sending"
  @FR-ORD-24
  Scenario: A Live order is released by itself only on strong evidence
    Given an unconfirmed Live order that has been absent for more than 10 minutes
    When no similar order works, no trade fits and the position is what it was before sending
    Then the order is released as not placed
    But if the position before sending is not known, it stays held

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/src/services/order_reconciler/mod.rs "an_unlisted_position_leaves_the_net_unknown"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "a_net_counts_a_carried_position_under_either_word"
  # Test: src-tauri/tests/it/scalping/carried.rs "an_entry_whose_position_is_shown_is_not_released"
  @FR-ORD-24
  Scenario: A position that may be the order's keeps it held
    Given an unconfirmed Live order for an NRML position in an NFO option
    When the position book shows that option under CNC, or a contract on NFO that OpenAlgo does not know
    Then the order is not released by itself

  # Source: src-tauri/src/brokers/common/book_span.rs
  # Test: src-tauri/tests/it/broker_deltaexchange.rs "as_proof_the_books_go_back_a_day"
  # Test: src-tauri/tests/it/broker_coindcx.rs "as_proof_the_books_go_back_a_day"
  # Test: src-tauri/tests/it/broker_coindcx.rs "as_proof_the_trades_of_yesterday_are_asked_for_too"
  @FR-ORD-24
  Scenario: A crypto order that filled just before midnight
    Given an order at Delta Exchange or CoinDCX that filled ten seconds before midnight in IST
    When OpenAlgo looks for it five minutes after midnight
    Then its order and its trade are found, as the last 24 hours are read
    But the Order Book and Trade Book pages show today only

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_sandbox_uncertain_exit_absent_from_repeated_reads_frees_the_leg_to_exit_again"
  # Test: src-tauri/src/services/order_reconciler/mod.rs "absence_needs_several_reads_over_time"
  # Test: src-tauri/tests/it/scalping.rs "a_sandbox_exit_without_an_answer_is_not_taken_for_not_placed"
  @FR-ORD-24
  Scenario: Sandbox mode knows its own orders
    Given an uncertain exit in sandbox mode
    When it is missing from 4 reads of the order book over at least 20 seconds
    Then it is released and the leg can exit again

  # Source: src-tauri/src/services/order_reconciler/mod.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_uncertain_exit_keeps_its_claim_across_a_restart"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_exit_that_cannot_be_recorded_is_not_sent"
  @FR-ORD-26
  Scenario: A restart does not forget an uncertain exit
    Given an uncertain exit was written down before it was sent
    When OpenAlgo is closed and opened again
    Then the exit is still unconfirmed and is not sent a second time
    And an exit that cannot be written down first is not sent at all

  # ---------------------- the caller goes away, a quit, a crash

  # Source: src-tauri/src/server/run_to_end.rs
  # Test: src-tauri/tests/it/strategy/request_end.rs "an_order_is_recorded_when_its_caller_leaves_before_the_broker_answers"
  # Test: src-tauri/tests/it/strategy/request_end.rs "a_start_goes_on_to_its_last_leg_when_its_page_is_closed"
  # Test: src-tauri/tests/it/strategy/request_end.rs "a_stop_sends_every_exit_when_its_page_is_closed"
  # Test: src-tauri/tests/it/strategy/request_end.rs "the_kill_switch_stops_the_run_it_waits_for_when_its_page_is_closed"
  @FR-ORD-38
  Scenario Outline: The page is closed before the broker has answered
    Given <request> is waiting for the broker
    When the page or program that sent it goes away
    Then <result>

    Examples:
      | request                                | result                                        |
      | an order of the REST API               | the order is recorded with its broker's id    |
      | a strategy start, at its second leg    | every leg is sent and recorded                |
      | a strategy stop, at its first exit     | every open leg is exited                      |
      | the kill switch, on a start            | the run is stopped and its legs are exited    |

  # Source: src-tauri/src/server/run_to_end.rs
  # Test: src-tauri/tests/it/strategy/request_end.rs "a_caller_that_leaves_while_sending_places_nothing"
  @FR-ORD-38
  Scenario: Half a request is never carried out
    Given a program is still sending an order
    When its connection breaks
    Then no order is placed

  # Source: src-tauri/src/server/run_to_end.rs
  # Test: src-tauri/src/server/run_to_end/tests.rs "live_updates_and_head_requests_end_with_their_caller"
  # Test: src-tauri/src/server/run_to_end/tests.rs "a_streamed_answer_ends_with_its_reader"
  @FR-ORD-38
  Scenario: Live updates and downloads end with their reader
    Given a page that reads live updates or a download
    When the page is closed
    Then OpenAlgo stops sending them

  # Source: src-tauri/src/state.rs
  # Test: src-tauri/tests/it/strategy/request_end.rs "a_quit_waits_for_an_order_on_its_way"
  # Test: src-tauri/tests/it/strategy/request_end.rs "a_caller_waiting_at_a_quit_gets_its_answer"
  # Test: src-tauri/src/server/run_to_end/tests.rs "the_wait_at_a_quit_is_bounded_and_takes_no_time_when_nothing_runs"
  @FR-ORD-39
  Scenario: OpenAlgo is quit while an order is on its way
    Given an order is waiting for the broker's answer
    When OpenAlgo is quit
    Then it waits up to 18 seconds for the answer and records the order
    But with no order on its way it quits at once

  # Source: src-tauri/src/state.rs
  # Test: src-tauri/tests/it/strategy/quit.rs "a_square_off_under_way_at_a_quit_sends_every_exit"
  # Test: src-tauri/tests/it/strategy/quit.rs "an_exit_sent_by_a_pass_over_the_order_book_is_recorded_at_a_quit"
  # Test: src-tauri/tests/it/strategy/quit.rs "an_exit_sent_by_a_fill_is_recorded_at_a_quit"
  # Test: src-tauri/tests/it/strategy/quit.rs "a_quit_does_not_wait_for_prices"
  @FR-ORD-39
  Scenario: OpenAlgo is quit while a strategy is closing its position
    Given a square-off of two legs whose first exit is at the broker
    When OpenAlgo is quit
    Then the exit of the second leg is sent too
    And both are recorded with the broker's id

  # Source: src-tauri/src/scalping/monitor/mod.rs
  # Test: src-tauri/tests/it/scalping.rs "a_split_stop_exit_under_way_at_a_quit_is_sent_whole"
  @FR-ORD-39
  Scenario: OpenAlgo is quit while a scalping stop is closing its position
    Given a stop whose exit needs three orders, the first of them at the broker
    When OpenAlgo is quit
    Then the other two orders are sent too
    And every answer is recorded with the stop

  # Source: src-tauri/src/state.rs
  # Test: src-tauri/tests/it/scalping.rs "a_stop_still_protects_while_a_quit_waits_for_another_order"
  # Test: src-tauri/tests/it/scalping.rs "no_exit_begins_once_a_quits_wait_is_over"
  @FR-ORD-39
  Scenario: A scalping stop is reached while OpenAlgo closes
    Given OpenAlgo is quit and waits for another order on its way
    When the price reaches a scalping stop
    Then the exit is sent and recorded
    But once nothing is on its way any more, no exit begins

  # Source: src-tauri/src/state.rs
  # Test: src-tauri/tests/it/strategy/quit.rs "once_closing_a_due_square_off_is_sent_and_a_due_start_is_not_made"
  # Test: src-tauri/src/flow/triggers/tests/monitor_runs.rs "nothing_fires_and_nothing_is_spent_once_openalgo_is_closing"
  # Test: src-tauri/tests/it/chartink.rs "a_quit_records_the_order_at_the_broker_and_sends_no_queued_one"
  @FR-ORD-39
  Scenario: Nothing new is started while OpenAlgo closes
    Given OpenAlgo is quit and waits for an order on its way
    When a scheduled start, a Flow schedule, a price alert or an order update falls due
    Then no order is sent for it
    And a Flow alert or schedule is still there at the next start
    But a square-off that is due is still sent

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_entry_on_its_way_when_openalgo_died_is_looked_for_after_the_restart"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_live_exit_on_its_way_when_openalgo_died_is_held_for_the_trader"
  @FR-ORD-40
  Scenario: OpenAlgo died while a strategy order was on its way
    Given a strategy order was sent and OpenAlgo died before the broker answered
    When OpenAlgo is opened again
    Then the order is unconfirmed and is looked for in the order book
    And while it is not found it stays held for the trader to check
    And it is not sent again

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_live_entry_of_an_earlier_day_is_never_released_by_itself"
  @FR-ORD-41
  Scenario: An unconfirmed entry is of an earlier day
    Given a Live strategy bought shares for delivery and the answer was lost
    When the next day the order book, trade book and positions are empty
    Then the order stays under Unconfirmed Orders
    And the trader is asked to look in the positions and holdings
    But on the day it was sent the same empty books show that it was not placed

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "another_accounts_empty_books_release_nothing"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "another_accounts_look_alike_is_not_this_order"
  # Test: src-tauri/tests/it/scalping.rs "another_accounts_books_do_not_settle_a_stop"
  @FR-ORD-42
  Scenario: The books of another account are read
    Given an unconfirmed Live order of one account
    And OpenAlgo is signed in to another account at the same broker
    When that account's books show no such order, or one just like it
    Then the order stays unconfirmed
    And it is settled once its own account is signed in
