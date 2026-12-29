Feature: Strategy module and risk management
  A trader sets up a strategy once: its legs, its stops and targets, its
  times. The app enters the legs, watches every price, exits by the trader's
  rules, and says so when an exit cannot be confirmed.

  # Source: src-tauri/src/strategy/validate.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_validation.rs "only_market_is_accepted"
  # Test: src-tauri/tests/it/strategy/strategy_module_validation.rs "intraday_needs_both_times_in_order"
  # Test: src-tauri/tests/it/strategy/strategy_module_validation.rs "an_atm_offset_is_one_of_fifty_either_side"
  # Test: src-tauri/tests/it/strategy/strategy_module_validation.rs "a_short_cash_leg_under_carry_is_refused"
  @FR-RMS-01 @FR-RMS-02 @FR-RMS-03
  Scenario Outline: A setting that cannot work is refused when the strategy is saved
    Given a trader is setting up a strategy
    When they save it with <setting>
    Then the strategy is not saved
    And they are told what is wrong with it

    Examples:
      | setting                                         |
      | a LIMIT price type                              |
      | an intraday exit time before the entry time     |
      | an intraday strategy without an exit time       |
      | a strike 51 steps from the money                |
      | a cash leg sold short with product CNC          |

  # Source: src-tauri/src/strategy/store/management.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_db.rs "a_running_strategy_cannot_be_edited_or_deleted"
  @FR-RMS-04
  Scenario: A running strategy cannot be changed under the trader's feet
    Given a strategy that is running
    When the trader edits or deletes it
    Then it is refused and the strategy stays as it was

  # Source: src-tauri/src/strategy/store/management.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_db.rs "an_edit_against_a_stale_revision_is_refused_and_a_saved_one_advances_it"
  @FR-RMS-04
  Scenario: An edit made from an outdated copy does not overwrite a newer one
    Given the same strategy is open in two windows
    And it was saved in the first window
    When the trader saves it in the second window
    Then the second save is refused

  # Source: src-tauri/src/strategy/engine/start.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "live_is_refused_unless_the_strategy_opted_in"
  # Test: src-tauri/tests/it/strategy/strategy_restx_api.rs "live_without_the_opt_in_is_a_409"
  @FR-RMS-05
  Scenario: Real money needs the trader's opt-in for that strategy
    Given a strategy where Live was never turned on
    When it is started in Live
    Then the start is refused with status 409
    And no order is sent

  # Source: src-tauri/src/server/routes/strategy_module.rs
  # Test: src-tauri/tests/it/strategy/strategy_restx_api.rs "mode_is_required_on_start_and_never_defaulted"
  @FR-RMS-06
  Scenario: A start that does not name its mode is refused
    Given a strategy that is stopped
    When a client starts it over the API without a mode
    Then the answer has status 400
    And nothing starts, neither in Live nor in Sandbox

  # Source: src-tauri/src/strategy/dispatch.rs
  # Test: src-tauri/tests/it/strategy/live_mode.rs "an_analyzer_toggle_mid_run_does_not_send_a_live_runs_exits_to_the_sandbox"
  # Test: src-tauri/tests/it/strategy/live_mode.rs "a_sandbox_run_never_reaches_the_broker_with_analyzer_off"
  @FR-RMS-07
  Scenario Outline: A run stays on the side it was started on
    Given a strategy running in <mode>
    When the trader turns analyzer mode <switch> and the run exits
    Then the exit goes to <destination>

    Examples:
      | mode    | switch | destination |
      | Live    | on     | the broker  |
      | Sandbox | off    | the sandbox |

  # Source: src-tauri/src/strategy/dispatch.rs
  # Test: src-tauri/tests/it/strategy/broker_binding.rs "a_stop_hit_while_logged_in_elsewhere_is_reported_once_and_sends_nothing"
  @FR-RMS-08 @FR-RMS-22
  Scenario: A stop that is hit while another broker is logged in sends nothing
    Given a Live run started at one broker
    And the app is now logged in to another broker
    When the price passes the leg's stop several times
    Then no order is sent to the other broker
    And the trader is told once that the run cannot exit

  # Source: src-tauri/src/strategy/run_owner.rs
  # Test: src-tauri/tests/it/strategy/broker_binding.rs "a_sign_in_to_another_broker_is_refused_while_a_live_run_trades_elsewhere"
  @FR-RMS-08
  Scenario: The broker cannot be changed while a Live run is open
    Given a Live run open at one broker
    When the trader signs in to another broker
    Then the sign-in is refused and the reason names the open run

  # Source: src-tauri/src/strategy/dispatch.rs
  # Test: src-tauri/tests/it/strategy/live_mode.rs "a_live_order_bypasses_the_action_center_queue"
  @FR-RMS-09
  Scenario: A strategy's orders do not wait for an approval
    Given the order mode is Semi-Auto
    When a Live strategy enters
    Then its order goes to the broker
    And nothing waits in the Action Center

  # Source: src-tauri/src/strategy/resolver.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_leg_that_cannot_be_resolved_stops_the_start_before_anything_is_claimed"
  @FR-RMS-10
  Scenario: Half a spread is never entered
    Given a strategy with two legs
    And one leg's contract does not exist
    When the strategy is started
    Then the start is refused
    And no order is sent for the other leg
    And the strategy is still stopped

  # Source: src-tauri/src/strategy/start_claim.rs
  # Test: src-tauri/tests/it/strategy/concurrency.rs "concurrent_starts_place_one_set_of_entries"
  @FR-RMS-11
  Scenario: Two starts at the same moment make one run
    Given a strategy that is stopped
    When the trader's click and an alert start it at the same moment
    Then there is one run with one set of entries

  # Source: src-tauri/src/strategy/start_claim.rs
  # Test: src-tauri/tests/it/strategy/concurrency.rs "an_edit_while_a_start_waits_refuses_the_start"
  # Test: src-tauri/tests/it/strategy/concurrency.rs "disabling_live_while_a_live_start_waits_refuses_the_start"
  # Test: src-tauri/tests/it/strategy/concurrency.rs "a_kill_switch_while_a_webhook_start_waits_refuses_the_start"
  @FR-RMS-12
  Scenario Outline: What the trader changes during a start counts
    Given a <start> that is waiting for a price
    When the trader <change>
    And the price arrives
    Then the start is refused and no order is sent

    Examples:
      | start         | change                         |
      | manual start  | saves the strategy with 4 lots |
      | Live start    | turns Live off                 |
      | webhook start | uses the kill switch           |

  # Source: src-tauri/src/strategy/engine/start.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "entries_are_placed_longs_first"
  @FR-RMS-13
  Scenario: Bought legs go first
    Given a spread with one sold and one bought option
    When the strategy starts
    Then the buy order is sent before the sell order

  # Source: src-tauri/src/strategy/engine/start.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "every_entry_rejected_finalises_the_run_rather_than_leaving_it_running"
  @FR-RMS-14
  Scenario: A start whose entries are all refused does not stand open
    Given a broker that rejects every order
    When the strategy starts
    Then its run is finished
    And the strategy shows as stopped, not as running

  # Source: src-tauri/src/strategy/engine/ticks.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_stop_loss_tick_exits_that_leg"
  @FR-RMS-15
  Scenario: A leg exits at its stop loss
    Given a leg sold at 100.00 with a stop loss of 20 points
    When the price reaches 120.00
    Then a market order buys that leg back

  # Source: src-tauri/src/strategy/engine/ticks.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "an_overall_stop_closes_the_whole_run"
  @FR-RMS-15
  Scenario: The overall stop loss closes every leg
    Given a running strategy with an overall stop loss
    When the loss of all legs together reaches it
    Then every open leg is exited and the run stops

  # Source: src-tauri/src/risk/models.rs
  # Test: src-tauri/tests/it/strategy/risk_vectors.rs "every_case_in_vectors_json_passes"
  # Test: src-tauri/src/risk/tests.rs "every_golden_vector_passes_through_the_decision_api"
  @FR-RMS-15 @FR-RMS-17
  Scenario: The same rules decide as in OpenAlgo web
    Given the 35 worked examples of stops, targets, trails and profit locks
    When each is given to the risk rules
    Then each decision is the expected one

  # Source: src-tauri/src/strategy/tick_feed/pending.rs
  # Test: src-tauri/tests/it/strategy/tick_bursts.rs "a_trail_raised_by_an_earlier_peak_exits_on_the_dip_after_it"
  # Test: src-tauri/tests/it/strategy/tick_paths.rs "every_generated_path_decides_as_evaluating_every_price_does"
  @FR-RMS-16
  Scenario: A dip after a new high exits, also inside one burst of prices
    Given a leg with a trailing stop
    When a burst of prices brings a new high and then a dip below the raised stop
    Then the leg is exited
    And the last price of the burst does not hide the dip

  # Source: src-tauri/src/risk/mod.rs
  # Test: src-tauri/src/risk/tests.rs "the_package_imports_nothing_that_does_io"
  @FR-RMS-17
  Scenario: A risk decision never waits for a disk or a network
    Given the rules for stops, targets and trails
    When a decision is made
    Then it is made from the prices and settings handed to it
    And it reads no database, no network and no clock

  # Source: src-tauri/src/risk/position.rs
  # Test: src-tauri/src/risk/tests.rs "an_unusable_tick_never_changes_anything"
  @FR-RMS-18
  Scenario Outline: An unusable price is ignored
    Given a bought leg with a trailing stop
    When a price of <price> arrives
    Then the stop does not move and the leg is not exited

    Examples:
      | price        |
      | 0            |
      | -1           |
      | nothing      |
      | not a number |

  # Source: src-tauri/src/risk/aggregate.rs
  # Test: src-tauri/src/risk/tests.rs "the_floor_never_falls_back"
  # Test: src-tauri/src/risk/tests.rs "lock_profit_fires_when_profit_falls_back_to_the_floor"
  @FR-RMS-19
  Scenario: A locked profit is kept
    Given a strategy that locks a profit of 3,000 once 5,000 is reached
    And its profit was above 5,000
    When the profit falls back to 3,000
    Then the whole run is stopped
    And the locked amount never went down on the way

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "trail_to_entry_fires_on_a_stop_driven_exit"
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_manual_close_does_not_trail_the_other_legs_to_entry"
  @FR-RMS-20
  Scenario Outline: Trail to entry follows a stop, not the trader's hand
    Given a run with two legs and "trail to entry" switched on
    When one leg is closed <how>
    Then the stop of the other leg <result>

    Examples:
      | how              | result                   |
      | by its own stop  | moves to its entry price |
      | by the trader    | stays where it was       |

  # Source: src-tauri/src/strategy/risk_adapter.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/trail_to_entry.rs "a_leg_leaving_at_its_target_leaves_the_overall_stop_on_for_the_others"
  # Test: src-tauri/tests/it/strategy/flip_stops/trail_to_entry.rs "a_refused_exit_brings_the_leg_back_into_trail_to_entry"
  # Test: src-tauri/tests/it/strategy/flip_stops/trail_to_entry.rs "a_leg_refused_at_its_target_has_its_stop_at_entry_for_the_next_price"
  @FR-RMS-20
  Scenario Outline: Trail to entry beside a leg that is leaving
    Given "trail to entry" switched on and an overall stop loss
    And the exit of one leg is at the broker
    When another leg is closed by its own stop
    Then the stop of the leaving leg is not moved
    And the overall stop loss stays on
    When the exit of the leaving leg <ends>
    Then <result>

    Examples:
      | ends       | result                                    |
      | fills      | the leg is closed                         |
      | is refused | the stop of that leg moves to its entry   |

  # Source: src-tauri/src/strategy/engine/ticks.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_daily_loss_limit_stops_the_run_on_the_session_total"
  @FR-RMS-21
  Scenario: The daily loss limit stops the run
    Given a running strategy with a daily loss limit of 1,000
    When its loss passes 1,000
    Then the run is stopped with the reason "daily_loss_limit"

  # Source: src-tauri/src/strategy/engine/ticks.rs
  # Test: src-tauri/tests/it/strategy/daily_loss.rs "the_limit_counts_what_the_earlier_runs_of_the_day_lost"
  # Test: src-tauri/tests/it/strategy/daily_loss.rs "an_earlier_profit_of_the_day_is_counted_too"
  # Test: src-tauri/tests/it/strategy/daily_loss.rs "the_limit_starts_afresh_at_three_in_the_morning"
  @FR-RMS-21
  Scenario: The daily loss limit counts the earlier runs of the day
    Given a daily loss limit of 1,000 and a run that already lost 800 today
    When the next run of the same trading day loses 200
    Then that run is stopped with the reason "daily_loss_limit"

  # Source: src-tauri/src/strategy/tick_context.rs
  # Test: src-tauri/tests/it/strategy/daily_loss.rs "a_sandbox_run_does_not_move_the_limit_of_a_live_run"
  @FR-RMS-21
  Scenario: A sandbox run does not move the limit of a Live run
    Given a daily loss limit of 1,000 and a sandbox run that made 5,000 today
    When a Live run of the same strategy loses 1,000
    Then the Live run is stopped with the reason "daily_loss_limit"

  # Source: src-tauri/src/strategy/engine/ticks.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "risk_that_cannot_be_acted_on_reaches_the_audit_trail_once_per_episode"
  @FR-RMS-22
  Scenario: A rule that fires without effect is told once
    Given a leg whose exit cannot be sent
    When the price stays beyond the stop for many ticks
    Then the event history has one entry about it, not one for each tick

  # Source: src-tauri/src/strategy/tick_feed.rs
  # Test: src-tauri/tests/it/strategy/tick_bursts.rs "a_slow_exit_raises_a_health_alert_until_it_is_placed"
  @FR-RMS-22
  Scenario: An exit that takes long shows on the Health page
    Given a stop was hit and the broker does not answer the exit
    When 15 seconds have passed
    Then the Health page shows an alert
    And the alert goes away once the exit is placed

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/concurrency.rs "a_stop_loss_and_a_manual_close_send_exactly_one_exit"
  @FR-RMS-23
  Scenario: The stop and the trader close the same leg at the same moment
    Given an open leg at its stop loss
    When the trader clicks close as the stop fires
    Then exactly one exit order is sent

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_exit_that_cannot_be_recorded_is_not_sent"
  @FR-RMS-24
  Scenario: An order that cannot be written down is not sent
    Given the database refuses to store an order
    When a leg has to be exited
    Then no exit is sent to the broker

  # Source: src-tauri/src/strategy/order_events.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_order_events.rs "a_fill_is_applied_exactly_once"
  # Test: src-tauri/tests/it/strategy/strategy_module_order_events.rs "the_leg_is_resized_to_what_actually_filled"
  # Test: src-tauri/tests/it/strategy/strategy_module_order_events.rs "a_fill_that_beats_its_row_is_held_and_replayed"
  @FR-RMS-25
  Scenario Outline: Fills are counted once and as they were
    Given an entry order of a running strategy
    When the broker <report>
    Then the leg <result>

    Examples:
      | report                                         | result                            |
      | reports the same fill twice                    | has the quantity of one fill      |
      | fills only part of the order                   | has the quantity that was filled  |
      | reports the fill before it answered the order  | is filled once the answer is here |

  # Source: src-tauri/src/strategy/engine/fills.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "an_entry_cancelled_after_its_part_was_closed_is_not_closed_again"
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "the_rest_of_an_entry_is_held_beside_what_was_closed_of_it"
  @FR-RMS-25
  Scenario Outline: An entry ends after part of it was closed
    Given an entry for 10 that filled 4, and the app was started again
    And its stop loss has closed those 4
    When the entry <ends>
    Then the leg holds <held>
    And <next>

    Examples:
      | ends                  | held    | next                                              |
      | is cancelled          | nothing | no further exit is sent                           |
      | fills the other 6 too | 6       | the trader is told, and the next exit is for 6    |

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/refused_entry_change.rs "the_old_side_of_a_flip_is_told_as_watched"
  # Test: src-tauri/tests/it/strategy/flip_stops/refused_entry_change.rs "what_had_filled_before_a_restart_is_told_as_watched"
  # Test: src-tauri/tests/it/strategy/flip_stops/refused_entry_change.rs "an_entry_alone_still_says_that_no_exit_goes_out"
  @FR-RMS-25
  Scenario Outline: The broker refuses to cancel an entry
    Given an entry that is still open at the broker, and <held>
    When the broker refuses to cancel it and shows it as rejected
    Then the trader reads <told>

    Examples:
      | held                                              | told                                                       |
      | the leg still holds 10 of the side it turns from  | that those 10 are watched, and not to close them there     |
      | 4 of it had filled before the app was restarted   | that those 4 are watched, and what more it fills with them |
      | nothing of the leg is held                        | that the leg sends no exit until the entry ends            |

  # Source: src-tauri/src/strategy/order_events.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "what_fills_while_the_first_part_is_closed_is_told_to_the_trader"
  # Test: src/pages/strategy/Detail.test.tsx "offers Close leg when"
  @FR-RMS-25
  Scenario: An entry fills on while its first part is being closed
    Given an entry for 10 that filled 4, and an exit for those 4 at the broker
    When the entry fills the other 6 and then the exit fills
    Then the leg holds 6 and the trader is told so
    And "Close leg" can be used again

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "an_exit_uses_the_symbol_the_run_holds_not_a_re_resolved_one"
  @FR-RMS-26
  Scenario: The contract that was entered is the contract that is exited
    Given a run that holds an at-the-money option
    And the index has moved, so another strike is at the money now
    When the run exits
    Then the order is for the option it holds

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_uncertain_exit_is_never_sent_again_while_the_stop_keeps_breaching"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "the_book_settles_an_uncertain_exit_once_and_the_leg_closes"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "an_uncertain_exit_keeps_its_claim_across_a_restart"
  @FR-RMS-27
  Scenario: An exit without an answer is not sent twice
    Given an exit was sent and the broker's answer was lost
    When the price keeps passing the stop
    Then no second exit is sent, also not after a restart
    And when the order book shows the exit as filled, the leg closes once

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_held_live_exit_is_listed_on_the_health_page_and_released_by_the_trader"
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "a_live_uncertain_exit_absent_from_the_book_is_held_until_the_trader_marks_it_not_placed"
  @FR-RMS-28
  Scenario: The trader decides about a Live exit nobody can find
    Given a Live exit without an answer that is not in the order book
    Then it is listed on the Health page and no new exit is sent
    When the trader has checked with the broker and marks it as not placed
    Then the leg can be exited again

  # Source: src-tauri/src/strategy/reconcile.rs
  # Test: src-tauri/tests/it/strategy/unconfirmed_orders.rs "not_placed_is_refused_while_the_books_show_the_order"
  @FR-RMS-28
  Scenario: An order the books show cannot be marked as not placed
    Given a held exit that the broker's books do show
    When the trader marks it as not placed
    Then that is refused

  # Source: src-tauri/src/strategy/engine/stop.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "the_run_finalises_when_the_last_exit_fills_not_when_it_is_placed"
  # Test: src/pages/strategy/Detail.test.tsx "does not promise a flat run before broker fills confirm it"
  @FR-RMS-29
  Scenario: A run is over when its exits have filled
    Given a running strategy
    When the trader stops it and the exits are sent
    Then the page does not say that the position is closed yet
    And the run ends when the last exit has filled

  # Source: src-tauri/src/strategy/engine/stop.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_stop_whose_exits_were_refused_leaves_the_run_open_and_managed"
  @FR-RMS-30
  Scenario: A refused exit does not leave the position unwatched
    Given a running strategy
    When the trader stops it and the broker refuses the exits
    Then the run is still open
    And its stops and targets still work

  # Source: src-tauri/src/strategy/engine/stop.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_engine.rs "a_stop_of_an_unfilled_entry_is_refused_and_retried_once_it_fills"
  @FR-RMS-31
  Scenario: Stopping while an entry is still open
    Given an entry order that has not filled
    When the trader stops the strategy
    Then a cancel is sent for the entry
    And if the entry fills all the same, that position is exited

  # Source: src-tauri/src/server/routes/strategy_module.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_api.rs "the_kill_switch_locks_and_flattens"
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "the_kill_switch_outranks_everything_a_caller_controls"
  @FR-RMS-32
  Scenario: The kill switch shuts the webhook
    Given a strategy with a webhook
    When the trader uses the kill switch
    Then every alert to that webhook is refused, whatever it contains
    And alerts are taken again only after the trader unlocks it

  # Source: src-tauri/src/strategy/engine/kill_switch.rs
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "the_kill_switch_closes_an_open_sandbox_run"
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "the_kill_switch_closes_a_live_run_at_the_broker_whatever_the_mode_switch_says"
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "the_webhook_is_locked_before_the_exits_are_sent"
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "a_refused_exit_is_told_and_pressing_again_closes_the_rest"
  @FR-RMS-32
  Scenario: The kill switch closes the open run
    Given a running strategy with open legs
    When the trader uses the kill switch
    Then the webhook is locked before the exits are sent
    And every open leg is exited

  # Source: src-tauri/src/strategy/engine/kill_switch.rs
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "a_start_still_placing_its_legs_sends_no_more_entries"
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "a_run_opened_as_the_switch_is_used_is_stopped_too"
  @FR-RMS-32
  Scenario: The kill switch is used while a run is starting
    Given a strategy whose start is still sending its entries
    When the trader uses the kill switch
    Then no further entry is sent
    And the legs already entered are exited

  # Source: src-tauri/src/strategy/engine/kill_switch.rs
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "a_start_still_in_progress_is_told_and_the_next_press_stops_it"
  @FR-RMS-32
  Scenario: The kill switch says when it could not stop a start yet
    Given a strategy whose start is held up before its run is opened
    When the trader uses the kill switch
    Then the answer says that a start is still in progress and to press it again
    And the next press stops the run the start opened

  # Source: src-tauri/src/strategy/engine/start.rs
  # Test: src-tauri/tests/it/strategy/kill_switch.rs "a_start_that_cannot_tell_whether_it_was_stopped_sends_nothing"
  @FR-RMS-32
  Scenario: A start that cannot read whether it was stopped
    Given a strategy that is about to send its entries
    When OpenAlgo cannot read whether a stop was asked for
    Then no entry is sent and the run is stopped

  # Source: src-tauri/src/strategy/scheduler.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "a_job_fires_once_in_its_ist_slot_within_the_grace"
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "a_slot_missed_by_more_than_the_grace_is_dropped"
  @FR-RMS-33
  Scenario Outline: A schedule runs at its time in IST or not at all
    Given a strategy scheduled to start at 09:20 IST
    When the app looks at its schedule <when>
    Then the strategy <result>

    Examples:
      | when                | result             |
      | within 60 seconds   | is started once    |
      | at 09:22 IST        | is not started     |

  # Source: src-tauri/src/strategy/scheduler.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "a_scheduled_live_start_without_the_opt_in_is_refused_and_recorded"
  @FR-RMS-05 @FR-RMS-33 @FR-RMS-42
  Scenario: A schedule does not get around the Live opt-in
    Given a Live schedule for a strategy where Live is turned off
    When its start time comes
    Then no order is sent
    And the event history says why it did not start

  # Source: src-tauri/src/strategy/scheduler.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "an_intraday_exit_time_is_squared_off_with_the_scheduler_switched_off"
  @FR-RMS-34
  Scenario: The intraday exit time holds without a schedule
    Given an intraday strategy the trader started by hand
    And its schedule is switched off
    When its exit time comes
    Then the run is squared off

  # Source: src-tauri/src/strategy/scheduler.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "slots_passed_over_in_sleep_square_off_late_and_report_a_missed_start"
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "a_square_off_from_an_earlier_session_is_reported_not_run"
  @FR-RMS-35
  Scenario Outline: The computer slept through a scheduled time
    Given the computer was asleep at the time of a <slot>
    When it wakes up
    Then the <slot> is <result>

    Examples:
      | slot                       | result                    |
      | square-off of today        | done now                  |
      | start of today             | reported and not made up  |
      | square-off of an older day | reported and not done     |

  # Source: src-tauri/src/strategy/recovery.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_recovery.rs "a_held_run_is_rebuilt_from_its_orders_and_checkpoint"
  # Test: src-tauri/tests/it/strategy/strategy_module_recovery.rs "a_run_that_died_flat_is_finished_at_startup"
  @FR-RMS-36
  Scenario Outline: Runs are picked up after a restart
    Given the app closed while a strategy was running
    And the run <position>
    When the app starts again
    Then the run <result>

    Examples:
      | position              | result                               |
      | held an open position | carries on with its legs and its stops |
      | was already flat      | is finished                          |

  # Source: src-tauri/src/strategy/recovery.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "a_run_waits_for_the_rest_of_an_entry_before_it_ends"
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "stop_cancels_the_rest_of_an_entry_whose_part_was_closed"
  @FR-RMS-36
  Scenario: The rest of an entry is waited for after a restart
    Given the app closed while an entry had filled in part and the rest was working
    And after the restart the filled part was closed
    Then the run stays open until the entry has filled or ended
    And a stop cancels the rest of the entry

  # Source: src-tauri/src/strategy/engine/exits.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "a_stop_on_a_later_day_does_not_wait_for_an_entry_of_the_day_before"
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "a_stop_on_a_later_day_closes_what_the_broker_says_was_filled"
  @FR-RMS-36
  Scenario Outline: A stop finds an entry of the day before that never ended
    Given a run that waits for the rest of an entry sent the day before
    When the run is stopped and the broker <answer>
    Then <result>

    Examples:
      | answer                         | result                                               |
      | has no word of that order      | the run ends, and the trader is told what is unknown |
      | says that more of it filled    | an exit is sent for what is held                     |

  # Source: src-tauri/src/strategy/recovery.rs
  # Test: src-tauri/tests/it/strategy/flip_stops/late_fills.rs "an_exit_that_had_filled_in_full_does_not_leave_the_run_unwatched"
  @FR-RMS-36
  Scenario: An exit had filled in full when the app closed
    Given the broker had reported an exit as filled in full and not yet as ended
    When the app starts again
    Then the leg is closed and the other legs keep their stops

  # Source: src-tauri/src/strategy/recovery.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_recovery.rs "a_durable_pending_stop_is_recovered_with_its_reason"
  # Test: src-tauri/tests/it/strategy/strategy_module_scheduler.rs "pending_stops_are_retried_by_the_reconcile_pass"
  @FR-RMS-37
  Scenario: A stop that was under way is finished after a restart
    Given the overall stop loss was closing a run when the app closed
    When the app starts again
    Then the run is still being stopped, with the same reason
    And the exits that are missing are tried again

  # Source: src-tauri/src/strategy/recovery.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_recovery.rs "a_claim_whose_run_was_never_opened_is_released_at_the_next_start"
  @FR-RMS-44
  Scenario: OpenAlgo died before a start had opened its run
    Given OpenAlgo died just after a strategy was asked to start
    And no order of it had been sent
    When OpenAlgo is opened again
    Then the strategy is stopped, and its event history says why
    And it can be started again

  # Source: src-tauri/src/strategy/signals.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_signals.rs "a_repeated_entry_is_a_noop_not_a_failure"
  # Test: src-tauri/tests/it/strategy/strategy_module_signals.rs "an_exit_for_a_position_not_held_is_a_noop"
  # Test: src-tauri/tests/it/strategy/strategy_module_signals.rs "signals_outside_the_trading_window_are_noops"
  @FR-RMS-38
  Scenario Outline: A signal with nothing to do sends no order
    Given a signal strategy where <state>
    When the signal <signal> arrives
    Then no order is sent
    And the answer says why

    Examples:
      | state                         | signal     |
      | the leg is already long       | long_entry |
      | the leg holds nothing         | long_exit  |
      | the trading window has closed | long_entry |

  # Source: src-tauri/src/strategy/signals/entries.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_signals.rs "an_opposite_entry_squares_first_then_opens"
  # Test: src-tauri/tests/it/strategy/strategy_module_order_events.rs "a_signal_flips_exit_fill_never_closes_the_new_position"
  @FR-RMS-39
  Scenario: A signal turns a long position into a short one
    Given a signal strategy that holds a long position
    When the signal "short_entry" arrives
    Then the long position is closed first
    And then the short position is opened
    And the fill of the first exit does not touch the new position

  # Source: src-tauri/src/strategy/signals.rs
  # Test: src-tauri/tests/it/strategy/concurrency.rs "two_alerts_on_one_bar_join_one_signal_run"
  @FR-RMS-11
  Scenario: Two alerts on one bar belong to one run
    Given a signal strategy with two symbols that is not running
    When an entry for each symbol arrives at the same moment
    Then both positions are opened in one run

  # Source: src-tauri/src/strategy/store/management.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_db.rs "a_token_is_shown_once_and_stored_only_as_a_digest"
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "the_token_never_reaches_the_audit_row"
  @FR-RMS-40
  Scenario: The webhook token is seen once
    Given the trader has made a new strategy
    Then its webhook token is shown to them once
    And only a digest of it is stored
    And the event history of its alerts does not contain it

  # Source: src-tauri/src/strategy/webhook/pipeline.rs
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "payload_errors_are_refused_with_400"
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "start_requires_a_mode_and_live_requires_the_opt_in"
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "an_address_outside_the_allowlist_is_refused_before_parsing"
  # Test: src-tauri/tests/it/strategy/strategy_module_webhook.rs "an_unknown_token_and_a_malformed_one_answer_identically"
  @FR-RMS-41
  Scenario Outline: An alert that must not trade is refused
    Given a strategy with a webhook and Live turned off
    When an alert arrives <problem>
    Then the answer has status <status>
    And no order is sent

    Examples:
      | problem                                   | status |
      | with an unknown token                     | 404    |
      | from an address that is not on the list   | 403    |
      | that is not JSON                          | 400    |
      | that starts the strategy without a mode   | 400    |
      | that starts the strategy in Live          | 403    |

  # Source: src-tauri/src/strategy/webhook.rs
  # Test: src-tauri/tests/it/strategy/webhook_security.rs "bad_attempts_lock_the_webhook_until_the_trader_unlocks_it"
  @FR-RMS-41
  Scenario: Ten bad alerts lock the webhook
    Given ten bad alerts reached a strategy's webhook within ten minutes
    When a correct alert arrives
    Then it is refused
    And alerts are taken again once the trader unlocks the webhook

  # Source: src-tauri/src/strategy/store.rs
  # Test: src-tauri/tests/it/strategy/strategy_restx_api.rs "list_status_runs_orders_and_events_have_the_web_shapes"
  @FR-RMS-42
  Scenario: The history of a strategy can be read
    Given a strategy that has run
    When a client reads its runs, orders and events over the API
    Then each is listed in the same form as on OpenAlgo web

  # Source: src-tauri/src/strategy/store/by_mode.rs
  # Test: src-tauri/tests/it/strategy/strategy_views.rs "realized_pnl_is_summed_per_mode_over_every_finalised_run"
  # Test: src/pages/strategy/Detail.modes.test.tsx "takes the cumulative realized of the book mode from the server (SM-05)"
  # Test: src/pages/strategy/Detail.modes.test.tsx "keeps a Sandbox residual out of the Live positions and lists it apart (SM-03)"
  @FR-RMS-43
  Scenario: Live and Sandbox results are kept apart
    Given a strategy that ran in Live and in Sandbox
    When the trader opens it
    Then the realized profit is shown for one mode, over all its runs
    And a position left by a Sandbox run is not listed among the Live ones
