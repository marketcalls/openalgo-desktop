Feature: Semi-Auto and the Action Center
  In Semi-Auto mode orders from outside wait until the trader approves them. An
  approval sends the order once, and never again when its outcome is not known.

  Background:
    Given a trader signed in to OpenAlgo with a broker connected
    And the order mode on the API Key page is Semi-Auto

  # Source: src-tauri/src/services/order_router.rs
  # Test: src-tauri/tests/it/webui2.rs "semi_auto_queues_then_approve_executes_once"
  @FR-ORD-27
  Scenario: An order from a client waits for approval
    When a client sends an order to /api/v1/placeorder
    Then the reply is "Order queued for approval in Action Center" with the mode semi_auto
    And nothing is sent to the broker
    And the Action Center shows the order as pending
    And the stored order does not contain the API key

  # Source: src-tauri/src/services/action_center_service.rs
  # Test: src-tauri/tests/it/webui2.rs "semi_auto_queues_then_approve_executes_once"
  # Test: src-tauri/tests/it/webui2.rs "racing_approvals_dispatch_once"
  @FR-ORD-29
  Scenario: Approving twice sends one order
    Given a pending order
    When it is approved in two windows at the same moment
    Then the broker receives one order
    And the second approval is told the order was already handled

  # Source: src-tauri/src/services/action_center_service.rs
  # Test: src-tauri/tests/it/webui2.rs "rejected_orders_never_execute"
  @FR-ORD-29
  Scenario: A rejected order is never sent
    Given a pending order
    When the trader rejects it with the reason "not today"
    Then the order is shown as rejected with that reason
    And approving it afterwards is refused
    And nothing is sent to the broker

  # Source: src-tauri/src/services/action_center_service.rs
  # Test: src-tauri/tests/it/webui2.rs "approve_all_and_other_queueable_types"
  @FR-ORD-29
  Scenario: Approve all
    Given a regular order and a smart order are pending
    When the trader chooses Approve all
    Then both are sent once
    And the trader is told how many were approved and how many were sent

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/webui2.rs "approve_all_and_other_queueable_types"
  # Test: src-tauri/tests/it/agent_orders.rs "semi_auto_queues_new_orders_and_refuses_the_rest"
  @FR-ORD-28
  Scenario Outline: What a client may not do in Semi-Auto mode
    Given the app is in Live mode
    When a client asks to <action>
    Then it is refused with status 403
    And nothing is queued and nothing is sent

    Examples:
      | action              |
      | modify an order     |
      | cancel an order     |
      | cancel all orders   |
      | close all positions |

  # Source: src-tauri/src/services/order_service.rs
  # Test: src/components/trading/PlaceOrderDialog.semiAuto.test.tsx "says the order waits in Action Center and closes, as placed"
  @FR-ORD-27
  Scenario: The place order dialog says the order waits
    When the trader sends an order from the place order dialog and it is queued
    Then the dialog closes and says the order waits in Action Center

  # Source: src-tauri/src/services/order_service.rs
  # Test: src-tauri/tests/it/webui2.rs "an_unreadable_order_mode_sends_nothing_for_an_api_client"
  # Test: src-tauri/tests/it/webui2.rs "a_stored_mode_that_is_neither_or_no_key_row_sends_nothing"
  @FR-ORD-31
  Scenario: The order mode cannot be read
    Given the saved order mode cannot be read
    When a client sends any order request
    Then it is refused with status 503 and "nothing was sent"
    And nothing is queued

  # Source: src/pages/ActionCenter.tsx
  # Test: src-tauri/tests/it/webui2.rs "an_approved_order_with_a_lost_answer_stays_unconfirmed"
  # Test: src/pages/ActionCenter.test.tsx "says an old send may still be running and warns against placing it again"
  # Test: src/pages/ActionCenter.test.tsx "offers no way to send it again"
  @FR-ORD-30
  Scenario: The answer to an approved order is lost
    Given the trader approved an order and the broker's answer was lost
    Then the order is not marked as rejected
    And the Action Center shows "Status unclear" and warns not to place it again
    And there is no button that sends it again

  # Source: src-tauri/src/services/action_center_service.rs
  # Test: src-tauri/tests/it/options_uncertainty.rs "an_approved_multi_leg_order_with_a_lost_leg_stays_unconfirmed_across_a_restart"
  @FR-ORD-30
  Scenario: A restart does not make an unclear order sendable
    Given an approved options order with one leg whose answer was lost
    When OpenAlgo is closed and opened again
    Then the order is still unclear and is not sent again

  # Source: src-tauri/src/services/action_center_service.rs
  # Test: src-tauri/tests/it/trading_runner.rs "an_approval_under_another_accounts_session_sends_nothing"
  @FR-ORD-04 @FR-ORD-29
  Scenario: A Live run's order is approved while another account is logged in
    Given a Live OpenScript run queued an order on one broker account
    And the trader is now logged in to another account
    When the trader approves the order
    Then nothing is sent
