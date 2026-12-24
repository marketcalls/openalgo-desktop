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
