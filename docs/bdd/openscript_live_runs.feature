Feature: OpenScript live runs
  A trader deploys a script on a symbol and lets it trade. Its orders go to
  the side the run was started on, each one once, and Stop closes what the
  script itself holds.

  # Source: src-tauri/src/trading/runner/store.rs
  # Test: src-tauri/tests/it/trading_runner.rs "start_page_orders_books_and_pause"
  @FR-OSC-01
  Scenario: A deployment has one run at a time
    Given a deployment that is running
    When it is started again
    Then the start is refused
    And the first run goes on

  # Source: src-tauri/src/trading/runner/store.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_refused_scheduled_start_is_a_health_alert_until_the_strategy_starts"
  # Test: src-tauri/src/trading/runner/store.rs "create_edit_clash_and_remove"
  @FR-OSC-01
  Scenario: The same script on two symbols
    Given one script deployed on SBIN and on INFY
    When the trader starts the deployment on SBIN
    Then the one on INFY is still stopped
    And it can be started, paused and stopped on its own

  # Source: src-tauri/src/trading/runner/launch.rs
  # Test: src-tauri/tests/it/trading_runner.rs "the_page_gets_the_inputs_its_run_started_with"
  @FR-OSC-02
  Scenario: Changed inputs wait for the next start
    Given a run that started with a quantity of 7
    When the trader saves a quantity of 1 for the deployment
    Then the run still trades with 7
    And the next start trades with 1

  # Source: src-tauri/src/trading/runner/launch.rs
  # Test: src-tauri/tests/it/trading_runner.rs "refusals_read_like_the_web"
  @FR-OSC-03
  Scenario: A draft cannot trade
    Given a script that was saved without a compiled program
    When the trader starts it
    Then the start is refused and the message says that there is no compiled program

  # Source: src-tauri/src/trading/runner/launch.rs
  # Test: src-tauri/tests/it/trading_runner.rs "an_exit_and_a_close_after_analyzer_mode_turns_on_stay_on_the_runs_side"
  # Test: src-tauri/tests/it/trading_runner.rs "live_runs_use_the_live_side_and_need_the_broker"
  @FR-OSC-04
  Scenario: A Live run is not moved by the analyzer mode switch
    Given a Live run that holds 3 shares at the broker
    When the trader turns analyzer mode on
    And the script sells 1 and the trader then stops the run
    Then both exits, of 1 and of 2, go to the broker
    And nothing goes to the sandbox

  # Source: src-tauri/src/trading/runner/launch.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_start_refuses_when_analyzer_mode_cannot_be_read"
  @FR-OSC-05
  Scenario: An unreadable analyzer setting is not taken for Live
    Given the app cannot read whether analyzer mode is on
    When the trader starts a deployment
    Then the start is refused with that reason
    And nothing runs

  # Source: src-tauri/src/trading/runner/launch.rs
  # Test: src-tauri/tests/it/trading_runner.rs "live_runs_use_the_live_side_and_need_the_broker"
  @FR-OSC-06
  Scenario: A Live run needs a broker
    Given analyzer mode is off and no broker is connected
    When the trader starts a deployment
    Then the start is refused and the message speaks of the broker

  # Source: src-tauri/src/trading/runner/elsewhere.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_live_run_sends_nothing_through_another_accounts_session"
  @FR-OSC-06
  Scenario: Another account never gets a run's orders
    Given a Live run started with one broker account
    When the app is logged in to another account
    Then nothing of the run is sent through that account

  # Source: src-tauri/src/services/live_owner.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_live_openscript_run_refuses_a_broker_switch_until_it_is_paused"
  @FR-OSC-07
  Scenario: The broker is switched only when no Live run is going on
    Given a Live run
    When the trader switches to another broker
    Then the switch is refused
    And it goes through once the run is paused

  # Source: src/runner/driver.ts
  # Test: src/runner/driver.test.ts "replays history without sending, then sends only on a confirmed bar"
  # Test: src/runner/driver.test.ts "a newest bar the clock has closed is replayed and never sent"
  @FR-OSC-08
  Scenario: Signals of the past are not traded
    Given a script that would have bought on yesterday's bars
    When its deployment is started
    Then no order is sent for the past bars
    And an order is sent for the next bar that closes with a signal

  # Source: src-tauri/src/trading/runner/repeats.rs
  # Test: src-tauri/tests/it/order_identity.rs "a_batch_sent_again_never_places_a_second_entry"
  @FR-OSC-09
  Scenario: The same order asked for twice is sent once
    Given a script's buy order was sent and the answer did not reach the run
    When the run asks for the same order again
    Then no second order is sent
    And the run is told what became of the first one

  # Source: src-tauri/src/trading/runner/reconcile.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_lost_entry_reply_keeps_the_intent_pending_and_blocks_new_orders"
  @FR-OSC-10
  Scenario: An entry without an answer holds back the next one
    Given an entry was sent and the broker's answer was lost
    When the script wants to buy again
    Then nothing new is sent
    And when the order book shows the first order as filled, the script sees that fill

  # Source: src-tauri/src/trading/runner/reconcile.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_held_live_exit_is_sent_again_only_after_the_trader_marks_it"
  # Test: src-tauri/tests/it/trading_runner.rs "a_lost_exit_reply_sends_one_sell_across_repeated_stops_and_a_restart"
  @FR-OSC-10 @FR-OSC-18
  Scenario: A Live exit nobody can find waits for the trader
    Given a Live run whose closing order got no answer
    When the trader presses Stop again
    Then no second sell order is sent
    And only after the trader has marked the first one as not placed does Stop send one

  # Source: src-tauri/src/trading/runner/page.rs
  # Test: src-tauri/tests/it/order_identity.rs "a_page_waiting_too_long_tells_the_trader_once"
  # Test: src/runner/identity.test.ts "after about a minute without an answer the trader is told; the batch stays pending"
  @FR-OSC-11
  Scenario: The trader hears about an order that is not answered
    Given an order of a run without an answer
    When about a minute has passed
    Then the run's log says so once
    And the Health page shows an alert until the answer is there

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "stop_never_closes_more_than_the_destination_holds"
  @FR-OSC-12 @FR-OSC-16
  Scenario Outline: Stop closes what the script holds and no more
    Given a run whose own orders bought 3
    And the account holds <held> of the same symbol
    When the trader presses Stop
    Then <result>

    Examples:
      | held    | result                                                   |
      | 0       | no order is sent and the run ends                        |
      | 2       | 2 are sold and the run ends                              |
      | short 3 | no order is sent and the message says the account is short |

  # Source: src-tauri/src/trading/runner/approval.rs
  # Test: src-tauri/tests/it/trading_runner.rs "an_order_approved_in_the_action_center_is_followed_by_its_run"
  # Test: src-tauri/tests/it/trading_runner.rs "an_order_rejected_in_the_action_center_is_rejected_for_its_run"
  @FR-OSC-13
  Scenario Outline: A run in Semi-Auto waits for the trader
    Given the order mode is Semi-Auto and a Live run
    When the script buys 3
    Then the order waits in the Action Center and nothing is sent
    When the trader <decision> it
    Then <result>

    Examples:
      | decision | result                                                 |
      | approves | it is sent, and its fill counts as the run's position  |
      | rejects  | it was never sent, and the script sees it as rejected  |

  # Source: src-tauri/src/trading/runner/orders.rs
  # Test: src-tauri/src/trading/runner/orders.rs "intents_become_orders_in_whole_units"
  @FR-OSC-14
  Scenario: A quantity that is not whole is refused
    Given a script that orders 1.5 shares
    When its bar closes
    Then no order is sent for it

  # Source: src-tauri/src/trading/runner/orders.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_bracket_stops_the_run_and_sends_nothing"
  @FR-OSC-14
  Scenario: A bracket order ends the run
    Given a running script that places a bracket order
    When that order comes
    Then nothing is sent
    And the run ends

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "start_page_orders_books_and_pause"
  @FR-OSC-15
  Scenario: Pause keeps the position
    Given a run that holds a position
    When the trader presses Pause
    Then the run ends
    And no order is sent

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_stop_waits_for_working_orders_to_finish"
  @FR-OSC-16
  Scenario: Stop first ends the open order, then closes what it filled
    Given a run with an open buy order for 10
    When the trader presses Stop and the order ends with 4 filled
    Then 4 are sold and the run ends

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_stop_waits_for_working_orders_to_finish"
  # Test: src-tauri/tests/it/trading_runner.rs "a_stop_that_cannot_read_its_orders_closes_nothing"
  @FR-OSC-16
  Scenario Outline: Stop does not guess
    Given a run where <problem>
    When the trader presses Stop
    Then nothing is sold
    And the run goes on and the message says why

    Examples:
      | problem                                        |
      | the open order cannot be cancelled             |
      | the run's own orders cannot be read            |

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "close_squares_the_position_or_stays_running"
  @FR-OSC-17
  Scenario: The closing order is refused
    Given a run that holds 3 shares
    When the trader presses Stop and the closing order is refused
    Then the message says that the strategy is still running
    And Stop can be pressed again and closes the 3

  # Source: src-tauri/src/trading/runner/ending.rs
  # Test: src-tauri/tests/it/trading_runner.rs "an_unfilled_exit_leaves_the_close_pending_and_halted"
  # Test: src-tauri/tests/it/trading_runner.rs "a_pending_close_survives_a_restart_without_a_second_exit"
  @FR-OSC-18
  Scenario: The closing order has not filled yet
    Given a run whose closing order is still open after the wait
    Then the message says that the close is pending
    And the script's new orders are not sent
    When the order fills and the trader presses Stop again
    Then no second closing order is sent and the run ends

  # Source: src-tauri/src/trading/runner/identity.rs
  # Test: src-tauri/tests/it/trading_runner.rs "stop_after_switching_sides_closes_only_this_side"
  # Test: src-tauri/tests/it/trading_runner.rs "a_sandbox_position_left_by_a_restart_is_never_closed_live"
  @FR-OSC-19
  Scenario: A sandbox position is not sold at the broker
    Given a deployment that was paused with a position in the sandbox
    And the trader holds the same symbol at the broker
    When the deployment is started in Live and stopped
    Then no order is sent to the broker

  # Source: src-tauri/src/trading/runner/identity.rs
  # Test: src-tauri/tests/it/order_identity.rs "a_paused_run_never_closes_another_brokers_position"
  # Test: src-tauri/tests/it/order_identity.rs "another_account_at_the_same_broker_is_another_destination"
  @FR-OSC-19
  Scenario: A position at one account is not closed at another
    Given a deployment that was paused with 3 shares at one broker account
    When the trader signs in to another account, starts the deployment and stops it
    Then no order is sent to the other account
    And the message says which account still holds the 3
    When the trader is back at the first account and stops a run there
    Then the 3 are sold

  # Source: src-tauri/src/trading/runner/mod.rs
  # Test: src-tauri/tests/it/trading_runner.rs "logout_pauses_every_run"
  # Test: src-tauri/tests/it/trading_runner.rs "shutdown_leaves_no_task_or_page_and_refuses_new_starts"
  @FR-OSC-20
  Scenario Outline: Runs end with the session and with the app
    Given a run is going on
    When <event>
    Then the run is paused

    Examples:
      | event                     |
      | the trader signs out      |
      | the app is quit           |

  # Source: src-tauri/src/trading/runner/mod.rs
  # Test: src-tauri/tests/it/trading_runner.rs "no_run_starts_again_by_itself_after_a_quit"
  @FR-OSC-20
  Scenario: No run starts again by itself
    Given a run was going on when the app was quit
    And its deployment has no schedule
    When the trader opens the app and signs in
    Then the deployment is stopped
    And it runs again only when the trader starts it

  # Source: src-tauri/src/trading/runner/mod.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_silent_page_is_noticed_and_its_run_ended"
  @FR-OSC-21 @desktop
  Scenario: A run that hangs is ended
    Given a run whose hidden window has stopped answering
    When it has been silent for longer than allowed
    Then the run is ended
    And its log says that it stopped answering

  # Source: src-tauri/src/trading/runner/embedded/limits.rs
  # Test: src-tauri/tests/it/trading_runner/embedded.rs "an_endless_loop_is_stopped_with_its_sentence_while_another_run_carries_on"
  # Test: src-tauri/tests/it/trading_runner/embedded.rs "a_heap_without_end_is_stopped_with_its_sentence_while_another_run_carries_on"
  # Test: src-tauri/tests/it/trading_runner/embedded.rs "one_live_bar_that_never_ends_is_stopped_at_the_bar_limit"
  @FR-OSC-22 @server
  Scenario Outline: One bad script does not stop the others
    Given two runs on a server
    When one of them <fault>
    Then that run is ended with a sentence that says why
    And the other run goes on

    Examples:
      | fault                            |
      | loops without end                |
      | takes more memory than allowed   |

  # Source: src-tauri/src/trading/runner/embedded/mod.rs
  # Test: src-tauri/tests/it/trading_runner/embedded.rs "one_run_more_than_the_host_runs_at_once_is_refused"
  @FR-OSC-23 @server
  Scenario: A server that runs as many scripts as it may
    Given a server that already runs the most scripts it runs at once
    When the trader starts one more
    Then the start is refused and the message says how many are running
    And it starts once another run has ended

  # Source: src-tauri/src/trading/runner/embedded/mod.rs
  # Test: src-tauri/tests/it/trading_runner/embedded.rs "a_live_run_trades_its_new_bar_in_the_sandbox_and_pauses_cleanly"
  # Test: src-tauri/tests/it/embedded_runner/conformance.rs "every_conformance_case_passes_in_the_embedded_runtime"
  @FR-OSC-08 @FR-OSC-15 @server
  Scenario: A server runs a script without a browser
    Given a deployment on a server in analyzer mode
    When it is started and a bar closes with a signal
    Then the order goes to the sandbox
    And no browser window is needed for it

  # Source: src-tauri/src/trading/runner/schedule.rs
  # Test: src-tauri/tests/it/trading_runner.rs "schedules_start_and_stop_on_the_ist_clock"
  # Test: src-tauri/src/trading/runner/schedule.rs "due_finds_each_crossing_once_and_skips_stale_starts"
  @FR-OSC-24
  Scenario Outline: A scheduled start
    Given a deployment scheduled for 10:05 IST on Mondays
    When it is Monday 10:05 IST and <state>
    Then the deployment <result>

    Examples:
      | state                               | result         |
      | the trader is signed in             | is started     |
      | the exchange is closed that day     | is not started |
      | nobody is signed in                 | is not started |

  # Source: src-tauri/src/trading/runner/schedule.rs
  # Test: src-tauri/src/trading/runner/schedule.rs "due_finds_each_crossing_once_and_skips_stale_starts"
  @FR-OSC-24
  Scenario: A start found late is not made up
    Given a deployment scheduled for 10:05 IST
    And the computer slept from 10:00 to 10:30 IST
    When it wakes up
    Then the deployment is not started

  # Source: src-tauri/src/trading/runner/mod.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_refused_scheduled_start_is_a_health_alert_until_the_strategy_starts"
  @FR-OSC-25
  Scenario: The trader learns that a scheduled start failed
    Given a scheduled start that is refused
    Then the Health page shows an alert with the strategy, the time and the reason
    And the alert goes away when that strategy is started

  # Source: src-tauri/src/trading/runner/mod.rs
  # Test: src-tauri/tests/it/trading_runner.rs "a_scheduled_stop_leaves_the_position_open"
  @FR-OSC-26
  Scenario: A scheduled stop leaves the position open
    Given a run that holds 3 shares and is scheduled to stop at 15:10 IST
    When it is 15:10 IST
    Then the run is ended
    And the 3 shares are still held
