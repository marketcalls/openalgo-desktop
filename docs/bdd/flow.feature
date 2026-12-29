Feature: Flow
  A trader draws a workflow and the app runs it: at a time, on a price, on an
  order update or on an alert from outside. A step that fails stops what
  depends on it, and the run's log says why.

  # Source: src-tauri/src/flow/validator/catalog.rs
  # Test: src/components/flow/panels/NodePalette.test.tsx "equals the backend validator's node types"
  # Test: src-tauri/src/flow/validator/tests/editor_parity.rs "the_validator_matches_the_editor_registry"
  # Test: src/components/flow/nodes/nodeTypes.test.tsx "registers the web 63 node types"
  @FR-FLOW-01
  Scenario Outline: The editor offers a node
    Given the trader opens the editor
    When they look at the tab "<tab>"
    Then they can put the node "<node>" on the canvas
    And it is stored with the type "<type>"

    Examples:
      | tab     | node              | type               |
      | Trigger | Schedule          | start              |
      | Trigger | Price Alert       | priceAlert         |
      | Trigger | Webhook           | webhookTrigger     |
      | Trigger | Order Update      | orderUpdateTrigger |
      | Action  | Place Order       | placeOrder         |
      | Action  | Smart Order       | smartOrder         |
      | Action  | Options Order     | optionsOrder       |
      | Action  | Multi-Leg         | optionsMultiOrder  |
      | Action  | Basket Order      | basketOrder        |
      | Action  | Split Order       | splitOrder         |
      | Action  | Modify Order      | modifyOrder        |
      | Action  | Cancel Order      | cancelOrder        |
      | Action  | Cancel All        | cancelAllOrders    |
      | Action  | Close Positions   | closePositions     |
      | Data    | Get Quote         | getQuote           |
      | Data    | Get Depth         | getDepth           |
      | Data    | Order Status      | getOrderStatus     |
      | Data    | History           | history            |
      | Data    | Indicator         | indicator          |
      | Data    | Strategy P&L      | strategyPnl        |
      | Data    | Prior Period OHLC | priorPeriodOhlc    |
      | Data    | Bar Offset        | barOffset          |
      | Data    | Open Position     | openPosition       |
      | Data    | Expiry Dates      | expiry             |
      | Data    | Intervals         | intervals          |
      | Data    | Calendar          | calendar           |
      | Data    | Multi Quotes      | multiQuotes        |
      | Data    | Symbol Info       | symbol             |
      | Data    | Option Symbol     | optionSymbol       |
      | Data    | Order Book        | orderBook          |
      | Data    | Trade Book        | tradeBook          |
      | Data    | Position Book     | positionBook       |
      | Data    | Synthetic Future  | syntheticFuture    |
      | Data    | Option Chain      | optionChain        |
      | Data    | Holdings          | holdings           |
      | Data    | Funds             | funds              |
      | Data    | Margin Calc       | margin             |
      | Stream  | Subscribe LTP     | subscribeLtp       |
      | Stream  | Subscribe Quote   | subscribeQuote     |
      | Stream  | Subscribe Depth   | subscribeDepth     |
      | Stream  | Unsubscribe       | unsubscribe        |
      | Logic   | Time Condition    | timeCondition      |
      | Logic   | Position Check    | positionCheck      |
      | Logic   | Fund Check        | fundCheck          |
      | Logic   | Price Check       | priceCondition     |
      | Logic   | Time Window       | timeWindow         |
      | Logic   | AND Gate          | andGate            |
      | Logic   | OR Gate           | orGate             |
      | Logic   | NOT Gate          | notGate            |
      | Logic   | Var Condition     | varCondition       |
      | Util    | Variable          | variable           |
      | Util    | Math              | mathExpression     |
      | Util    | Log               | log                |
      | Util    | Telegram          | telegramAlert      |
      | Util    | WhatsApp          | whatsappAlert      |
      | Util    | Slack             | slackAlert         |
      | Util    | Discord           | discordAlert       |
      | Util    | Delay             | delay              |
      | Util    | Wait Until        | waitUntil          |
      | Util    | Group             | group              |
      | Util    | HTTP Request      | httpRequest        |
      | Util    | Holidays          | holidays           |
      | Util    | Timings           | timings            |

  # Source: src/pages/flow/FlowEditor.tsx
  # Test: e2e/flow/guards.spec.ts "7. leaving the editor with unsaved changes asks first"
  @FR-FLOW-02
  Scenario: Unsaved work is not lost by a click
    Given the trader added a node and did not save
    When they go back to the list of workflows
    Then they are asked whether to leave without saving
    And "Stay" keeps the editor and the new node

  # Source: src-tauri/src/flow/validator/mod.rs
  # Test: src-tauri/src/server/tests/flow_triggers.rs "activation_and_deactivation_follow_the_webs_guards"
  # Test: src-tauri/src/server/tests/flow.rs "run_now_refuses_an_unrunnable_workflow"
  @FR-FLOW-03
  Scenario Outline: An empty workflow does not start
    Given a workflow without any node
    When the trader clicks "<button>"
    Then it is refused and the message says what is missing

    Examples:
      | button   |
      | Activate |
      | Run Now  |

  # Source: src-tauri/src/flow/validator/graph.rs
  # Test: src-tauri/src/flow/validator/tests/rules.rs "v085_a_gate_wired_to_fewer_inputs_than_it_declares_is_refused"
  @FR-FLOW-03
  Scenario: An AND gate with a missing wire is refused
    Given an AND gate set to 3 inputs with 2 of them connected
    When the workflow is checked
    Then the fault names the gate, the 3 inputs and the 2 that are connected

  # Source: src-tauri/src/flow/service/activation.rs
  # Test: src-tauri/src/flow/service/tests.rs "a_changed_trigger_of_an_active_workflow_is_registered_again"
  # Test: src-tauri/src/flow/service/tests.rs "a_trigger_that_cannot_be_registered_deactivates_the_workflow"
  @FR-FLOW-04
  Scenario Outline: The schedule of an active workflow is changed
    Given an active workflow scheduled for 09:15 IST
    When the trader saves it with another time and that schedule <outcome>
    Then the workflow <result>

    Examples:
      | outcome       | result                                         |
      | can be set    | is active and runs at the new time             |
      | cannot be set | is inactive and the editor says to activate it |

  # Source: src/components/desktop/FlowRunNow.tsx
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "asks first, naming the workflow and the real orders, with Cancel as the default"
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "runs at once"
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "asks when the mode cannot be read"
  @FR-FLOW-31
  Scenario Outline: Run Now asks before real orders
    Given <mode>
    When the trader clicks "Run Now"
    Then <what happens>

    Examples:
      | mode                                     | what happens                                                                                      |
      | OpenAlgo is in Live mode                 | they are asked, the workflow is named, "Cancel" is the default and nothing runs before the answer |
      | OpenAlgo is in analyzer mode             | the workflow runs at once                                                                         |
      | OpenAlgo cannot tell which mode it is in | they are asked, as in Live mode                                                                   |

  # Source: src/components/desktop/FlowRunNow.tsx
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "asks again when Live became Analyzer before the answer"
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "asks when Analyzer became Live while the canvas was being saved"
  # Test: src/pages/flow/FlowEditor.runNow.test.tsx "says that nothing has run when the mode cannot be read after the answer"
  @FR-FLOW-31
  Scenario: The mode is switched before the run starts
    Given the trader clicked "Run Now" in one mode
    When another program switches the mode before the run starts
    Then nothing has run and they are asked again, with the mode OpenAlgo is in now

  # Source: src-tauri/src/flow/executor/mod.rs
  # Test: src-tauri/src/flow/executor/tests/run.rs "one_run_per_workflow_at_a_time"
  @FR-FLOW-05
  Scenario: A second trigger during a run
    Given a workflow that is running
    When it is triggered again
    Then the answer is "Workflow is already running"
    And it does not run a second time afterwards

  # Source: src-tauri/src/flow/executor/walk.rs
  # Test: src-tauri/src/flow/executor/tests.rs "a_failed_node_stops_its_branch_only"
  @FR-FLOW-06
  Scenario: A refused order does not announce itself as placed
    Given a workflow where an order is followed by a Telegram message
    And another branch reads a quote
    When the broker refuses the order
    Then no message is sent
    And the other branch still runs
    And the run's log has the broker's reason

  # Source: src-tauri/src/flow/nodes/options.rs
  # Test: src-tauri/src/flow/executor/tests/multi_leg.rs "a_short_leg_keeps_its_exit_when_the_other_leg_is_refused"
  # Test: src-tauri/src/flow/executor/tests/multi_leg.rs "a_short_leg_keeps_its_exit_when_the_other_has_no_answer"
  # Test: src-tauri/src/flow/executor/tests/multi_leg.rs "nothing_follows_a_straddle_that_was_not_placed"
  @FR-FLOW-06
  Scenario Outline: A leg that was placed keeps the exit drawn for it
    Given a workflow that sells a call and a put and then places its exit
    When the broker <answers>
    Then the run is marked as failed and names the leg that is missing
    And the exit <follows>

    Examples:
      | answers                                        | follows       |
      | takes the call and refuses the put             | is placed     |
      | takes the put and does not answer for the call | is placed     |
      | refuses both                                   | is not placed |
      | does not answer for either                     | is not placed |

  # Source: src-tauri/src/flow/executor/walk.rs
  # Test: src-tauri/src/flow/executor/tests.rs "a_condition_that_could_not_be_evaluated_takes_neither_branch"
  # Test: src-tauri/src/flow/nodes/conditions/tests.rs "position_check_refuses_rather_than_reading_zero"
  @FR-FLOW-07
  Scenario: A condition that cannot be decided decides nothing
    Given a workflow that buys when there is no position and exits otherwise
    When the position book cannot be read
    Then neither the buying nor the exiting branch runs

  # Source: src-tauri/src/flow/executor/mod.rs
  # Test: src-tauri/src/flow/executor/tests.rs "runaway_graphs_end_the_run"
  @FR-FLOW-08
  Scenario: A workflow that runs in circles is ended
    Given a workflow whose nodes lead back to each other
    When it runs
    Then the run is ended and its log says which limit it reached

  # Source: src-tauri/src/flow/store/executions.rs
  # Test: src-tauri/src/flow/executor/tests/w6_app.rs "opening_the_app_closes_a_run_left_running"
  @FR-FLOW-09
  Scenario: A run that was cut off is not shown as running
    Given the app closed while a workflow was running
    When the app is opened again
    Then the history shows that this run did not finish

  # Source: src-tauri/src/flow/store/executions.rs
  # Test: src-tauri/src/flow/store/executions/tests.rs "history_is_trimmed_by_count_and_age"
  @FR-FLOW-09
  Scenario: The history does not grow without end
    Given a workflow that ran more than 500 times
    When it runs again
    Then its newest 500 runs are kept
    And runs older than 30 days are gone

  # Source: src-tauri/src/flow/contract/node.rs
  # Test: src-tauri/src/flow/nodes/order_api_tests.rs "a_flow_order_in_semi_auto_is_queued"
  # Test: src-tauri/src/flow/contract/node.rs "orders_carry_the_workflow_name_unless_tagged"
  @FR-FLOW-10
  Scenario: A workflow's order waits for approval in Semi-Auto
    Given the order mode is Semi-Auto
    When a workflow places an order
    Then the order waits in the Action Center under the workflow's name
    And nothing is sent to the broker

  # Source: src-tauri/src/flow/nodes/data.rs
  # Test: src-tauri/src/flow/nodes/data_tests/app.rs "account_nodes_follow_analyzer_mode"
  # Test: src-tauri/src/flow/nodes/internal/tests.rs "a_strike_leg_in_analyzer_mode_never_reaches_the_broker"
  @FR-FLOW-10
  Scenario: A workflow in analyzer mode works with the sandbox
    Given analyzer mode is on
    When a workflow places an order and reads funds and positions
    Then the order goes to the sandbox
    And the funds and positions are the sandbox's

  # Source: src-tauri/src/flow/executor/walk.rs
  # Test: src-tauri/src/flow/executor/tests.rs "an_order_with_an_unresolved_field_is_not_sent"
  @FR-FLOW-11
  Scenario: An order with an unfilled placeholder is not sent
    Given an order node whose symbol is "{{webhook.symbol}}"
    When the workflow runs without such a field
    Then no order is sent and the run's log names the field

  # Source: src-tauri/src/flow/nodes/orders.rs
  # Test: src-tauri/src/flow/nodes/orders/tests.rs "a_lost_answer_is_never_sent_again_and_stops_the_branch"
  @FR-FLOW-12
  Scenario: An order without an answer is not repeated
    Given a workflow whose single order was sent and got no answer
    Then the workflow does not send it again
    And the nodes after it do not run

  # Source: src-tauri/src/flow/nodes/internal.rs
  # Test: src-tauri/src/flow/nodes/internal/tests.rs "a_scoped_close_closes_only_that_position"
  # Test: src-tauri/src/flow/nodes/internal/tests.rs "semi_auto_refuses_a_scoped_close"
  @FR-FLOW-13
  Scenario Outline: Close Positions for one symbol
    Given open positions in SBIN and INFY
    And the order mode is <order mode>
    When a Close Positions node for SBIN runs
    Then <result>

    Examples:
      | order mode | result                                      |
      | Auto       | SBIN is closed and INFY is still open       |
      | Semi-Auto  | nothing is sent and the node says it cannot |

  # Source: src-tauri/src/flow/validator/structure.rs
  # Test: src-tauri/src/flow/validator/tests/web_validator.rs "rejects_malformed_workflows"
  @FR-FLOW-14
  Scenario: Two triggers in one workflow are refused
    Given a workflow with two trigger nodes
    When the trader activates it
    Then it is refused because a workflow has one trigger

  # Source: src-tauri/src/flow/triggers/scheduler.rs
  # Test: src-tauri/src/flow/triggers/scheduler/tests.rs "daily_honours_its_days"
  # Test: src-tauri/src/flow/triggers/scheduler/tests.rs "once_runs_at_its_date_and_time_in_ist"
  # Test: src-tauri/src/flow/triggers/scheduler/tests.rs "an_interval_is_aligned_to_the_ist_clock"
  @FR-FLOW-15
  Scenario Outline: A schedule follows the clock in India
    Given a workflow scheduled <schedule>
    Then its next run is <next run>

    Examples:
      | schedule                                | next run                             |
      | daily at 09:15                          | 09:15 IST of the next chosen day     |
      | once on 2 November 2026 at 10:00        | 10:00 IST on that date               |
      | every 5 minutes, activated at 10:07 IST | 10:10 IST, and then every 5 minutes  |

  # Source: src-tauri/src/flow/nodes/timing.rs
  # Test: src-tauri/src/flow/nodes/timing/tests.rs "the_gate_reads_the_apps_calendar"
  @FR-FLOW-15
  Scenario Outline: A schedule for market hours only
    Given a workflow scheduled for the market hours of <exchange> only
    When its time comes on <moment>
    Then the workflow <result>

    Examples:
      | exchange | moment                | result       |
      | NSE      | a Tuesday at 12:00    | runs         |
      | NSE      | a Saturday at 12:00   | does not run |
      | NSE      | a Tuesday at 15:40    | does not run |
      | MCX      | a Tuesday at 22:30    | runs         |

  # Source: src-tauri/src/flow/triggers/scheduler.rs
  # Test: src-tauri/src/flow/triggers/scheduler/tests.rs "a_restart_catches_up_only_within_the_grace"
  @FR-FLOW-16
  Scenario Outline: The app was closed at the scheduled time
    Given a workflow scheduled daily at 09:15 IST
    When the app is opened at <opened>
    Then today's run is <result>

    Examples:
      | opened       | result   |
      | 09:15:40 IST | done     |
      | 09:20:00 IST | left out |

  # Source: src-tauri/src/flow/triggers/restore.rs
  # Test: src-tauri/src/flow/triggers/tests.rs "start_up_restores_the_active_triggers"
  @FR-FLOW-17
  Scenario: Active workflows are watched again after a restart
    Given active workflows with a schedule, a price alert and an order update
    When the app is started again
    Then all three are waiting for their triggers
    And a workflow whose trigger has no symbol is made inactive

  # Source: src-tauri/src/flow/triggers/runs.rs
  # Test: src-tauri/src/flow/triggers/tests.rs "a_trigger_while_signed_out_is_skipped_and_recorded"
  @FR-FLOW-18
  Scenario: A schedule comes while the trader is signed out
    Given an active workflow and a trader who is signed out
    When its scheduled time comes
    Then the workflow does not run
    And its history says that OpenAlgo was signed out
    And the workflow is still active

  # Source: src-tauri/src/flow/triggers/price_monitor.rs
  # Test: src-tauri/src/server/tests/flow_triggers.rs "a_price_alert_run_trusts_its_tick_and_retires_a_one_shot"
  @FR-FLOW-19
  Scenario Outline: What a price alert does after it ran
    Given an active workflow with a price alert set to "<setting>"
    When the price passes the level and the workflow has run
    Then the workflow is <state>

    Examples:
      | setting    | state    |
      | once       | inactive |
      | every time | active   |

  # Source: src-tauri/src/flow/triggers/scheduler.rs
  # Test: src-tauri/src/flow/triggers/tests.rs "a_one_time_schedule_retires_its_workflow"
  @FR-FLOW-19
  Scenario: A one-time schedule does not come back
    Given a workflow scheduled once, for a time that has passed
    When the app is started again
    Then the workflow is inactive and does not run

  # Source: src-tauri/src/flow/triggers/price_monitor.rs
  # Test: src-tauri/src/server/tests/flow_triggers/monitors.rs "the_poll_quotes_each_alert_and_fires_only_on_a_real_price"
  @FR-FLOW-20
  Scenario: A missing price does not run a workflow
    Given a price alert for SBIN above 800.00
    When the broker answers with a price of zero or refuses the quote
    Then the workflow does not run
    And it runs when a price of 812.75 arrives

  # Source: src-tauri/src/flow/service/webhooks.rs
  # Test: src-tauri/src/server/tests/flow_triggers.rs "a_webhook_runs_its_workflow_with_the_payload"
  # Test: src-tauri/src/flow/service/webhooks/tests.rs "the_secret_is_checked_as_the_auth_type_says"
  # Test: e2e/flow/webhook.spec.ts "4. a webhook with its secret runs; without it, refused"
  @FR-FLOW-21
  Scenario Outline: When an alert runs a workflow
    Given a workflow with a webhook trigger
    When an alert arrives and <condition>
    Then the answer has status <status>

    Examples:
      | condition                                | status |
      | all is well                              | 200    |
      | the webhook is switched off              | 403    |
      | the workflow is not active               | 403    |
      | the alert has no secret or a wrong one   | 401    |

  # Source: src-tauri/src/flow/service/webhooks.rs
  # Test: src-tauri/src/server/tests/flow_triggers.rs "a_webhook_runs_its_workflow_with_the_payload"
  @FR-FLOW-22
  Scenario: The alert's fields are there, its secret is not
    Given a workflow that logs the symbol, the quantity and the secret of the alert
    When an alert for 5 SBIN arrives with the right secret
    Then the log shows SBIN and 5
    And the secret is not in the log

  # Source: src-tauri/src/flow/service/webhook_guard.rs
  # Test: src-tauri/src/server/tests/flow_triggers.rs "wrong_secrets_lock_the_webhook"
  # Test: src-tauri/src/flow/service/webhook_guard.rs "wrong_secrets_lock_the_webhook_until_unlocked_or_expired"
  @FR-FLOW-23
  Scenario: Guessing the secret locks the webhook
    Given ten alerts with wrong secrets reached a workflow's webhook
    When an alert with the right secret arrives
    Then it is refused and the answer says how to unlock the webhook
    When the trader makes a new secret
    Then an alert with the new secret runs the workflow

  # Source: src-tauri/src/flow/service/webhooks.rs
  # Test: src-tauri/src/server/tests/flow_triggers/public.rs "a_secret_in_the_url_never_reaches_a_log"
  @FR-FLOW-24
  Scenario: A secret in the address stays out of the logs
    Given a workflow whose secret is sent in the address
    When an alert arrives
    Then the traffic log shows the call without the token and without the secret

  # Source: src-tauri/src/flow/nodes/http/guard.rs
  # Test: src-tauri/src/flow/nodes/http/tests.rs "non_public_destinations_are_refused"
  # Test: src-tauri/src/flow/nodes/http/tests.rs "carrier_grade_nat_is_refused"
  # Test: src-tauri/src/flow/nodes/http/tests.rs "the_request_goes_to_the_vetted_address"
  @FR-FLOW-25
  Scenario Outline: The HTTP Request node stays out of the trader's network
    Given an HTTP Request node for <address>
    When the workflow runs
    Then nothing is sent and the node says why

    Examples:
      | address                         |
      | http://127.0.0.1:5000/          |
      | http://192.168.1.1/             |
      | http://169.254.169.254/         |
      | http://100.64.0.1/              |

  # Source: src-tauri/src/flow/nodes/http/client.rs
  # Test: src-tauri/src/flow/nodes/http/client/tests.rs "a_redirect_is_answered_not_followed"
  # Test: src-tauri/src/flow/nodes/http/client/tests.rs "a_response_over_five_megabytes_is_refused"
  @FR-FLOW-26
  Scenario Outline: The other side answers oddly
    Given an HTTP Request node for a public address
    When the other side answers with <answer>
    Then <result>

    Examples:
      | answer                 | result                                       |
      | a redirect             | the node returns it and calls no new address |
      | more than 5 MB         | the node fails                               |

  # Source: src-tauri/src/flow/nodes/http/mod.rs
  # Test: src-tauri/src/flow/nodes/http/tests.rs "analyzer_mode_still_sends_the_request"
  @FR-FLOW-27
  Scenario: Analyzer mode does not hold back an HTTP request
    Given analyzer mode is on
    When a workflow with an HTTP Request node runs
    Then the request is sent

  # Source: src-tauri/src/flow/service/transfer.rs
  # Test: src-tauri/src/server/tests/flow.rs "a_web_export_round_trips_unchanged"
  # Test: e2e/flow/import-export.spec.ts "3. import a web export, run it, export it in the web format"
  @FR-FLOW-28
  Scenario: A workflow moves from OpenAlgo web to the desktop and back
    Given a workflow exported from OpenAlgo web
    When the trader imports it and exports it again
    Then its nodes and connections are the same as before

  # Source: src-tauri/src/flow/nodes/books.rs
  # Test: src-tauri/src/flow/nodes/data_tests/strategy_modes.rs "a_workflow_reads_only_the_mode_openalgo_is_in"
  # Test: src-tauri/src/flow/nodes/data_tests/pnl.rs "the_node_reports_and_refuses_as_the_web"
  @FR-FLOW-32
  Scenario: The profit of a workflow is of one mode
    Given a workflow traded in the sandbox and in Live
    When its Strategy P&L node runs in Live
    Then it counts the Live trades only, and its mode is "live"
    But when the positions cannot be read the node fails, and never answers zero

  # Source: src-tauri/src/flow/service/transfer.rs
  # Test: src-tauri/src/server/tests/flow_rules.rs "import_migrates_then_validates"
  @FR-FLOW-28
  Scenario: An old workflow is brought up to date
    Given an exported workflow with the settings of an older version
    When the trader imports it
    Then it is stored with today's settings
    And the trader is told what was changed

  # Source: src-tauri/src/flow/service/transfer.rs
  # Test: src-tauri/src/server/tests/flow.rs "a_web_export_round_trips_unchanged"
  # Test: e2e/flow/import-export.spec.ts "3. import a web export, run it, export it in the web format"
  @FR-FLOW-29
  Scenario: An import is a workflow of its own
    Given a workflow named "EMA crossover" was exported
    When the trader imports it
    Then the new workflow is named "EMA crossover (imported)" and is inactive
    And the export has no webhook address and no secret

  # Source: src-tauri/src/flow/store/workflows.rs
  # Test: src-tauri/src/server/tests/flow.rs "no_workflow_holds_an_api_key"
  # Test: src-tauri/src/server/tests/flow_triggers/key_rotation.rs "a_run_after_the_key_is_regenerated_uses_the_new_key"
  @FR-FLOW-30
  Scenario: A new API key needs no change to a workflow
    Given an active workflow
    When the trader makes a new API key
    Then the next run works with the new key
    And no workflow and no export contains a key
