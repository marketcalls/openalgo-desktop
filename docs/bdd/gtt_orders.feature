Feature: GTT orders
  A GTT waits for a trigger price, for days if need be, and then places its order.
  SINGLE has one trigger. OCO has a stop loss and a target, and one cancels the
  other.

  Background:
    Given a trader signed in to OpenAlgo with a broker connected

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/tests/it/api_v1_events.rs "live_order_endpoints_publish_web_events"
  @FR-ORD-33
  Scenario: A live GTT is placed, changed and cancelled
    Given a broker with GTT orders, in Live mode
    When a client places a GTT, modifies it and cancels it
    Then the broker receives each request once
    And each reply holds the trigger id

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/src/services/gtt_service.rs "only_the_webs_gtt_brokers_route_live_gtts"
  @FR-ORD-33
  Scenario Outline: Brokers with live GTT orders
    Given the trader is logged in to <broker> in Live mode
    When a client places a GTT
    Then the request goes to <broker>

    Examples:
      | broker    |
      | Angel One |
      | Dhan      |
      | Firstock  |
      | Fyers     |
      | IndMoney  |
      | Pocketful |
      | Rupeezy   |
      | Upstox    |
      | Zerodha   |

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/src/services/gtt_service.rs "only_the_webs_gtt_brokers_route_live_gtts"
  @FR-ORD-33
  Scenario: A broker without GTT orders
    Given the trader is logged in to a broker that is not in that list, in Live mode
    When a client places a GTT
    Then it is refused with status 501, saying GTT orders are not supported for that broker yet

  # Source: src-tauri/src/brokers/firstock/gtt.rs
  # Test: src-tauri/src/brokers/firstock/gtt/tests.rs "what_firstock_cannot_take_is_refused_before_anything_is_sent"
  @FR-ORD-33
  Scenario: Firstock takes a stop loss and a target together only
    Given the trader is logged in to Firstock in Live mode
    When a client places a GTT of type SINGLE
    Then it is refused with status 400, saying to choose OCO and set both
    And nothing is sent to Firstock

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/src/brokers/firstock/gtt/tests.rs "the_service_answers_501_for_the_book_and_502_for_an_unclear_order"
  @FR-ORD-35
  Scenario: Firstock does not list its OCO orders
    Given the trader is logged in to Firstock in Live mode
    When a client asks for the GTT book
    Then the answer is status 501, saying to see them in the Firstock app
    And it is never an empty book

  # Source: src-tauri/src/services/schemas.rs
  # Test: src-tauri/src/services/schemas.rs "gtt_rules"
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-ORD-32
  Scenario Outline: A GTT that cannot work is refused
    When a client places a GTT <problem>
    Then it is refused with status 400
    And no trigger is stored or sent

    Examples:
      | problem                               |
      | for the product MIS                   |
      | of type OCO with one trigger missing  |
      | of type OCO with one limit missing    |

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/tests/it/order_quantity_safety.rs "a_fractional_gtt_never_reaches_the_broker"
  # Test: src-tauri/tests/it/order_quantity_safety.rs "an_oversize_gtt_is_refused_on_every_exchange_and_from_the_page"
  @FR-ORD-15 @FR-ORD-16
  Scenario: A GTT size is never cut to fit
    When a client places a live GTT for 0.5, or any GTT for more than 2,147,483,647
    Then it is refused, on the crypto exchange too
    And changing the size on the GTT page follows the same rule

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/src/services/gtt_service.rs "an_unconfirmed_gtt_placement_is_never_read_as_refused"
  # Test: src-tauri/src/services/gtt_service.rs "a_gtt_with_no_definite_answer_says_to_check"
  # Test: src-tauri/src/brokers/firstock/gtt/tests.rs "an_unclear_answer_is_sent_once_and_says_to_check"
  @FR-ORD-34
  Scenario: The answer to a GTT is lost
    When the broker's answer to a GTT placement is lost
    Then it is not reported as refused
    And with Pocketful and IndMoney the message says to check the GTT list before placing it again
    And with Firstock it says to check the Firstock app

  # Source: src-tauri/src/services/gtt_service.rs
  # Test: src-tauri/src/services/gtt_service.rs "active_entries_come_first_stably"
  # Test: src-tauri/tests/it/api_v1_contract.rs "every_web_fixture_replays_against_the_desktop"
  @FR-ORD-35
  Scenario: The GTT book shows active triggers first
    Given one cancelled GTT and one active GTT
    When a client asks for the GTT book with status all
    Then the active GTT comes first
    And without a status only the active one is listed

  # Source: src/components/trading/GttTab.tsx
  # Test: src/components/trading/GttTab.test.tsx "does not cancel while the host refuses"
  @FR-ORD-11
  Scenario: The chart's GTT tab respects a refusal
    Given the trading page does not allow a cancel right now
    When the trader presses Cancel on a GTT
    Then the GTT is not cancelled

  # Source: src/components/trading/GttTab.tsx
  # Test: src/components/trading/GttTab.test.tsx "never keeps one mode's triggers as the other's while the new book is read"
  # Test: src/components/trading/GttTab.test.tsx "drops a book that was on its way when the mode changed"
  @FR-ACC-20
  Scenario: The GTT tab after a switch between Live and analyzer mode
    Given the GTT tab lists the triggers of Live mode
    When the trader switches to analyzer mode
    Then they go at once, with their Cancel and Modify buttons
    And the triggers of analyzer mode take their place once they are read
