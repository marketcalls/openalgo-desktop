Feature: The charting terminal
  A trader reads several charts at once, trades from them, and finds drawings,
  indicators and layouts again on the next day and on the phone.

  Background:
    Given the trader is signed in and a broker is connected
    And the charting terminal is open

  # Source: src/pages/Trading.tsx
  # Test: none
  @FR-CHT-01 @no-automated-test
  Scenario: The terminal opens with One-Click off
    Given the terminal was never used on this computer
    When the trader looks at the toolbar
    Then One-Click is off

  # Source: src/pages/Trading.tsx
  # Test: none
  @FR-CHT-01 @no-automated-test
  Scenario: Opening a workspace turns One-Click off
    Given One-Click is on
    When the trader opens a saved workspace
    Then One-Click is off

  # Source: src/lib/trading/terminal.ts
  # Test: src/lib/trading/terminal.test.ts "carries the pane product and the terminal strategy tag through"
  # Test: src/lib/trading/terminal.test.ts "puts the clicked price on a limit and nothing on its trigger"
  @FR-CHT-02
  Scenario: Buying from the chart opens the ticket first
    Given One-Click is off and the chart shows SBIN with product MIS
    When the trader chooses a limit sell at 820 from the chart's menu
    Then the order ticket opens with SBIN, SELL, LIMIT, 820 and MIS filled in
    And nothing is sent until the trader confirms the ticket

  # Source: src/lib/trading/terminal.ts
  # Test: src/lib/trading/terminal.test.ts "opens the ticket only after replay, quote-only, freeze and stop-side checks"
  @FR-CHT-03
  Scenario Outline: The chart refuses an order that cannot work
    When the trader starts <order> from the chart
    Then the chart says why it is refused
    And neither a ticket nor an order follows

    Examples:
      | order                                           |
      | an order over the freeze limit of the contract  |
      | a buy stop below the last price                 |
      | an order on an index that is quote-only         |
      | an order while market replay is on              |

  # Source: src/components/trading/SymbolSearchDialog.tsx
  # Test: src/components/trading/SymbolSearchDialog.test.tsx "warns that a computed chart cannot be traded"
  @FR-CHT-03
  Scenario: A chart computed from two symbols cannot be traded
    When the trader types the ratio of two symbols into the symbol search
    Then the search says that a computed chart cannot be traded

  # Source: src/lib/trading/terminal.ts
  # Test: none
  @FR-CHT-04 @no-automated-test
  Scenario: A double click sends one order
    Given One-Click is on
    When the trader clicks Buy twice within 120 ms
    Then one order is sent

  # Source: src/lib/trading/terminal.ts
  # Test: src/lib/trading/replayTradingLock.test.ts "refuses a market order from the on-chart buttons"
  # Test: src/lib/trading/replayTradingLock.test.ts "refuses the modify that a released order-line drag commits"
  # Test: src/lib/trading/replayTradingLock.test.ts "refuses the cancel box on an order line"
  # Test: src/lib/trading/terminalWorkspace.test.ts "locks order tickets while replay history is loading"
  # Test: src/components/trading/dock/orderActions.test.ts "sends nothing while trading is locked"
  # Test: src/components/trading/GttTab.test.tsx "does not cancel while the host refuses"
  @FR-CHT-05
  Scenario Outline: Nothing is traded on replayed prices
    Given market replay is on
    When the trader tries to <action>
    Then it is refused
    And nothing reaches the broker

    Examples:
      | action                                    |
      | buy with the chart's Buy button           |
      | confirm an order ticket                   |
      | drag a working order to another price     |
      | cancel an order on the chart              |
      | cancel an order or close a position in the dock |
      | cancel a GTT order                        |

  # Source: src/lib/trading/terminal.ts
  # Test: src/lib/trading/terminalWorkspace.test.ts "locks every terminal order ticket throughout an external grid transition"
  @FR-CHT-05
  Scenario: No order goes while a workspace loads
    Given a saved workspace is loading
    When the trader confirms an order ticket
    Then the order is refused because the workspace is loading
    And it can be sent once the workspace is open

  # Source: src/lib/trading/semiAutoQueue.ts
  # Test: src/lib/trading/semiAutoQueue.test.ts "is reported as waiting in Action Center, not as a failure"
  # Test: src/components/trading/PlaceOrderDialog.semiAuto.test.tsx "says the order waits in Action Center and closes, as placed"
  @FR-CHT-06
  Scenario: A chart order in Semi-Auto
    Given the order mode is Semi-Auto
    When the trader sends an order from the chart
    Then the terminal says that it waits for approval in Action Center
    And it is not shown as an error

  # Source: src/components/trading/ChartPane.tsx
  # Test: src/components/trading/ChartPane.actions.test.tsx "closes through the dock route only after a confirmation naming side, quantity and product"
  # Test: src/components/trading/ChartPane.actions.test.tsx "says sandbox in analyzer mode, and the server is told so"
  @FR-CHT-07
  Scenario Outline: Closing a position from the chart asks first
    Given the app is in <mode> mode
    And the trader is long 260 of a NIFTY future with product NRML
    When the trader chooses "Close position" in the chart's menu
    Then a question names SELL 260 (4 lots), the symbol and NRML
    And it says that the order goes to <destination>
    And the position is closed once, after the trader confirms

    Examples:
      | mode     | destination |
      | Live     | the broker  |
      | Analyzer | the sandbox |

  # Source: src/components/trading/ChartPane.tsx
  # Test: src/components/trading/ChartPane.actions.test.tsx "reverses by closing, then opening the ticket for the new side without sending it"
  # Test: src/components/trading/ChartPane.actions.test.tsx "opens no ticket when the close was refused"
  @FR-CHT-07
  Scenario: Reversing is never one order of twice the size
    Given the trader is long 260 of a NIFTY future
    When the trader reverses the position from the chart's menu
    Then the position is closed
    And a ticket to sell 260 opens and is not sent
    But no ticket opens when the close was refused

  # Source: src/components/trading/dock/useWithdrawOnSwitch.ts
  # Test: src/components/trading/ChartPane.actions.test.tsx "takes back the question of %s when OpenAlgo changes to Live"
  # Test: src/components/trading/dock/TradingDock.test.tsx "takes its question back when OpenAlgo changes the mode, and says so"
  # Test: src/components/trading/dock/TradingDock.test.tsx "takes back the question of Cancel all too: those are the orders of the other mode"
  @FR-CHT-07
  Scenario: A question about a sandbox position is not answered in Live
    Given the terminal asks whether to close a sandbox position
    When OpenAlgo changes to Live before the trader answers
    Then the question goes away
    And the trader is told that nothing was sent

  # Source: src/components/trading/ChartPane.tsx
  # Test: src/components/trading/ChartPane.actions.test.tsx "sends nothing for half when the position moved since the menu opened"
  # Test: src/components/trading/ChartPane.actions.test.tsx "closes half in whole lots on the closing side, through the ticket path"
  @FR-CHT-08
  Scenario: Half of a position that has changed meanwhile
    Given the chart's menu was opened with 260 held
    And the position is 130 by now
    When the trader confirms "Close half"
    Then nothing is sent
    And the trader is told that the position changed

  # Source: src/components/trading/dock/orderActions.ts
  # Test: src/components/trading/dock/orderActions.test.ts "cancel sends the order id and reports success"
  # Test: src/components/trading/dock/orderActions.test.ts "close sends symbol, exchange and product to the square-off route"
  @FR-CHT-09
  Scenario: Acting on one row of the dock
    Given the dock lists a working order and an open SBIN position
    When the trader cancels the order and closes the position from their rows
    Then only that order is cancelled
    And only SBIN with that product is squared off

  # Source: src/components/trading/dock/orderActions.ts
  # Test: src/components/trading/dock/TradingDock.test.tsx "names the mode the dock shows (%s)"
  # Test: src/components/trading/dock/TradingDock.test.tsx "refused in %s, says so and shows the mode OpenAlgo is in"
  # Test: src/components/trading/ChartPane.actions.test.tsx "says sandbox in analyzer mode, and the server is told so"
  # Test: src-tauri/src/server/tests/position_strategies.rs "a_close_pressed_in_the_other_mode_closes_nothing"
  @FR-CHT-09
  Scenario Outline: A close from the terminal never reaches the other mode
    Given the terminal shows <shown>
    And OpenAlgo was switched to <now> somewhere else, which the terminal has not heard of
    When the trader confirms Close or Close all in the dock, or Close position on the chart
    Then nothing is closed
    And the trader is told that OpenAlgo is in <now> mode
    And the terminal shows <now>

    Examples:
      | shown   | now     |
      | Sandbox | Live    |
      | Live    | Sandbox |

  # Source: src/lib/trading/workspaceGrid.ts
  # Test: src/lib/trading/workspaceGrid.test.ts "round trips all cells in the $id preset"
  # Test: src/components/trading/ChartPane.test.tsx "shares one toolbar and routes actions without recreating either terminal"
  @FR-CHT-10
  Scenario Outline: The chart grid
    When the trader chooses the layout <layout>
    Then <charts> charts are shown under one toolbar
    And saving the workspace keeps every one of them

    Examples:
      | layout    | charts |
      | Single    | 1      |
      | 2 columns | 2      |
      | 2 rows    | 2      |
      | 1 + 2     | 3      |
      | 2 × 2     | 4      |
      | 3 × 2     | 6      |
      | 4 × 2     | 8      |

  # Source: src/lib/trading/workspaceTransition.ts
  # Test: src/lib/trading/workspaceTransition.test.ts "keeps the old grid until all panes and the catalog commit are ready"
  # Test: src/lib/trading/workspaceTransition.test.ts "destroys every staged owner on pane failure and retains the previous grid"
  @FR-CHT-11
  Scenario: A workspace that cannot be loaded does not cost the charts on screen
    Given four charts are on screen
    When the trader opens a workspace and one of its charts has no history
    Then the opening fails with the reason
    And the four charts stay as they were

  # Source: src/lib/trading/timeframeFeed.ts
  # Test: src/lib/trading/timeframeFeed.test.ts "anchors history and live seven-minute bars to each session, including the next day"
  # Test: src/components/trading/TimeframeMenu.test.tsx "validates whole numbers and refuses unavailable seconds without saving them"
  @FR-CHT-12
  Scenario: A seven-minute chart
    Given the broker serves one-minute candles
    When the trader adds an interval of 7 minutes
    Then its candles are counted from the open of each session
    But an interval in seconds is refused when the broker has no seconds

  # Source: src/lib/trading/quickEntry.ts
  # Test: src/components/trading/ChartPane.test.tsx "opens the symbol search holding the letter typed, with the caret after it"
  # Test: src/components/trading/ChartPane.test.tsx "opens the interval box on a digit and changes the interval on Enter"
  # Test: src/lib/trading/quickEntry.test.ts "never steals a key from a field, a dialog or the order ticket"
  @FR-CHT-13
  Scenario: Typing on a chart
    When the trader types "r" on the selected chart
    Then the symbol search opens with "r" in it
    When the trader types "15" and Enter on the chart
    Then the chart changes to 15 minutes
    But a digit typed into the quantity field stays in that field

  # Source: src-tauri/src/db/sqlite/watchlist.rs
  # Test: src-tauri/src/db/sqlite/watchlist.rs "crud_caps_and_reorder"
  @FR-CHT-14
  Scenario: Watchlists are kept by OpenAlgo
    Given the trader has a list "Main" with SBIN and INFY
    When INFY is added again
    Then the list still holds it once
    And another user name cannot change the list
    And a 51st list is refused

  # Source: src/components/trading/WatchlistPanel.tsx
  # Test: src/components/trading/WatchlistPanel.test.tsx "shows --, not a green +0.00%, when there is no previous close"
  # Test: src/components/trading/WatchlistPanel.test.tsx "shows -- rather than a zero for an instrument with no quote"
  # Test: src/components/trading/WatchlistPanel.test.tsx "reports a failed load as an error with a retry, not as an empty list"
  @FR-CHT-15
  Scenario: An unknown move is not shown as no move
    Given RELIANCE has a last price and no known previous close
    When the watchlist shows it
    Then its last price is shown
    And its change reads --
    When the watchlists cannot be loaded at all
    Then an error with Retry is shown, not an empty list

  # Source: src/components/trading/WatchlistPanel.tsx
  # Test: src/components/trading/WatchlistPanel.keys.test.tsx "moves down and up from the clicked row, charting each row it lands on"
  # Test: src/components/trading/WatchlistPanel.keys.test.tsx "charts the row a held key is let go on, not every row on the way"
  @FR-CHT-14
  Scenario: Walking a watchlist with the arrow keys
    Given the trader clicked SBIN in the watchlist
    When the trader presses the Down arrow
    Then the next instrument is charted
    When the trader holds the arrow key
    Then only the instrument the key is let go on is charted

  # Source: src/lib/trading/drawTools.tsx
  # Test: src/lib/trading/drawTools.test.tsx "exposes each installed drawing tool exactly once"
  @FR-CHT-16
  Scenario: Every drawing tool can be found
    When the trader opens the groups of the drawing rail
    Then every drawing tool of the charting engine is there exactly once

  # Source: src/lib/trading/drawingScope.ts
  # Test: src/lib/trading/terminalDrawingsPerSymbol.test.ts "leaves one symbol’s drawings behind and brings them back"
  # Test: src/lib/trading/terminalDrawingsPerSymbol.test.ts "opens with every drawing as it was: anchors, text, levels and lock"
  @FR-CHT-17
  Scenario: Drawings stay with their symbol
    Given the trader drew three lines on INFY
    When the chart changes to TCS
    Then the INFY drawings are not shown
    When the chart changes back to INFY
    Then the three drawings are there again, with their text and lock

  # Source: src/components/trading/ChartPane.tsx
  # Test: src/components/trading/ChartPane.test.tsx "removes every drawing only once the trader confirms"
  @FR-CHT-18
  Scenario: Removing all drawings asks first
    Given INFY has five drawings
    When the trader chooses to remove all drawings
    Then a question names five drawings and INFY
    And nothing is removed if the trader keeps them

  # Source: src/lib/trading/timeframeFeed.ts
  # Test: src/lib/trading/timeframeFeed.test.ts "warms daily history independently and withholds the current unfinished daily value"
  @FR-CHT-19
  Scenario: A daily average on an intraday chart
    Given a 5-minute chart that shows two days
    When the trader adds a 200-day average with the timeframe Daily
    Then 200 completed days are loaded for it
    And today's unfinished day is not used

  # Source: src/lib/trading/customIndicators.ts
  # Test: src/components/trading/ChartPane.test.tsx "rebuilds on every picker open, so a newly saved script appears"
  # Test: src/lib/trading/customIndicators.test.ts "treats an edited file as new, so a fix is picked up"
  # Test: src/lib/trading/customIndicators.test.ts "reports a module it cannot import instead of throwing"
  @FR-CHT-20
  Scenario: Adding and correcting a custom indicator
    Given the trader put an indicator file into the indicators folder
    When the trader opens the indicator picker
    Then the indicator is offered without a restart
    When the trader corrects the file and opens the picker again
    Then the corrected version is loaded
    And a file that cannot be loaded is reported

  # Source: src-tauri/src/trading/indicators.rs
  # Test: src-tauri/tests/it/trading_files.rs "indicators_need_the_user_and_serve_es_modules"
  @FR-CHT-21
  Scenario: Only the indicators folder is served, and only to the trader
    Given a file "secret.js" lies beside the indicators folder
    When someone who is not signed in asks for the list of indicators
    Then it is refused
    When the signed-in trader's page asks for "../secret.js"
    Then the file is not served

  # Source: src/lib/trading/alertRuntime.ts
  # Test: src/lib/trading/terminalAlerts.test.ts "delivers live events locally and retains a triggered once record across reload"
  # Test: src/lib/trading/terminalAlerts.test.ts "suppresses evaluation throughout replay selection, loading, playback and resume"
  @FR-CHT-22
  Scenario: An alert that fires once
    Given an alert to fire once when the price crosses 105
    When the live price reaches 106
    Then the trader is told once
    And after a reload the alert does not fire again at 110
    And a replayed price of 110 never fires an alert

  # Source: src/lib/trading/alertDelivery.ts
  # Test: src/lib/trading/alertDelivery.test.ts "makes a sound and shows a notification, and sends nothing outward"
  # Test: src/lib/trading/alertDelivery.test.ts "still sends to WhatsApp when Telegram refused"
  # Test: src/lib/trading/alertDelivery.test.ts "names which channel failed, in words a trader can act on"
  @FR-CHT-23
  Scenario: Where an alert is delivered
    Given an alert with nothing chosen under "When it fires"
    When it fires
    Then there is a sound and a notification, and no message is sent
    Given an alert for Telegram and WhatsApp, and Telegram refuses
    When it fires
    Then WhatsApp still gets the message
    And the trader is told that Telegram failed

  # Source: src-tauri/src/db/sqlite/alert_log.rs
  # Test: src/components/trading/AlertsPanel.test.tsx "says an alert only fires while the chart is open, and that firings are kept"
  # Test: src-tauri/src/db/sqlite/alert_log.rs "records_lists_trims_and_clears"
  @FR-CHT-24
  Scenario: The log of fired alerts
    When the trader opens the Log tab of the Alerts panel
    Then it says that an alert fires only while the chart is open
    And what fired in the last 90 days is kept there

  # Source: src/hooks/useChartSync.ts
  # Test: src/hooks/useChartSync.test.tsx "sends one PUT 2 s after a change, and one for three quick changes"
  # Test: src/pages/Trading.test.tsx "sends nothing for a wheel zoom, a pan or a click that only focuses another pane"
  # Test: src/pages/Trading.test.tsx "sends nothing for an alert that fires, a history load or the One-Click switch"
  @FR-CHT-25
  Scenario: Three quick changes are one save
    When the trader moves a drawing three times within two seconds
    Then one save goes to OpenAlgo, with the last position
    When the trader zooms and pans
    Then nothing is saved

  # Source: src-tauri/src/server/routes/chart_sync.rs
  # Test: src-tauri/src/server/tests/chart_sync_devices.rs "only_a_device_with_charts_or_the_session_reads_the_setup"
  # Test: src-tauri/src/server/tests/chart_sync_devices.rs "through_a_tunnel_only_a_devices_token_reads_the_setup"
  # Test: src-tauri/src/server/tests/chart_sync.rs "without_a_session_nothing_is_read_or_stored"
  @FR-CHT-26
  Scenario Outline: Who can read the chart setup
    When <reader> asks for the chart setup
    Then it is <answer>

    Examples:
      | reader                                                     | answer  |
      | the signed-in trader's browser                             | given   |
      | a phone that was allowed to read charts                    | given   |
      | a phone that was allowed to read market data only          | refused |
      | a program with the API key                                 | refused |
      | a browser session through the ngrok tunnel                 | refused |
      | a phone that was allowed to read charts through the tunnel | given   |

  # Source: src-tauri/src/trading/chart_sync/credentials.rs
  # Test: src-tauri/src/server/tests/chart_sync.rs "a_credential_in_the_body_is_removed_and_counted"
  # Test: src-tauri/src/server/tests/chart_sync.rs "credentials_that_cannot_be_read_pause_the_save_and_the_reads"
  @FR-CHT-27
  Scenario: An API key in an indicator setting
    Given an indicator setting holds a web address with the trader's API key
    When the chart setup is saved
    Then the stored setup does not hold the key
    And the answer counts one removed credential
    When a stored broker token cannot be read
    Then chart sync is paused and says what to do

  # Source: src-tauri/src/trading/chart_sync/modules/mod.rs
  # Test: src-tauri/src/server/tests/chart_sync_devices.rs "a_device_gets_openscript_and_never_a_custom_javascript_indicator"
  # Test: src-tauri/src/server/tests/chart_sync_devices.rs "a_device_with_charts_reads_its_lists_in_display_order"
  @FR-CHT-28
  Scenario: What a phone receives
    Given a custom JavaScript indicator and an OpenScript study are on the charts
    When a phone that may read charts reads the setup
    Then it gets the OpenScript study as plain text
    And the JavaScript indicator is named as not available on devices
    And it reads the watchlists in the order the trader gave them

  # Source: src-tauri/src/trading/chart_sync/service/save.rs
  # Test: src-tauri/src/server/tests/chart_sync.rs "one_bad_entry_is_skipped_and_the_rest_stores"
  @FR-CHT-29
  Scenario: One unreadable drawing document
    Given one of four drawing documents has a version OpenAlgo does not know
    When the setup is saved
    Then the other three are stored
    And the answer names the one that was left out and why

  # Source: src-tauri/src/trading/chart_sync/service/save.rs
  # Test: src-tauri/src/trading/chart_sync/service/tests.rs "two_browsers_restoring_end_with_the_newer_acknowledged_copy"
  # Test: src-tauri/src/trading/chart_sync/service/tests.rs "acked_at_newer_than_the_stored_copy_replaces_it_and_keeps_that_time"
  @FR-CHT-30
  Scenario: Two browsers hold different drawings of INFY
    Given one browser's copy is from 25 November and the other's from 26 November
    When both save their copy, in any order
    Then the copy of 26 November is stored

  # Source: src/hooks/useChartSync.ts
  # Test: src/hooks/useChartSync.test.tsx "says nothing on screen while no device reads charts"
  # Test: src/hooks/useChartSync.test.tsx "says the design's sentences once per page while a device reads charts"
  @FR-CHT-31
  Scenario: A failing sync is told only when it matters
    Given chart sync keeps failing
    When no phone reads the charts
    Then the terminal shows no message
    When a phone reads the charts
    Then the terminal says once that chart sync is failing

  # Source: src-tauri/src/services/chart_prefs_service.rs
  # Test: src-tauri/tests/it/api_v1_chart.rs "saved_preferences_are_read_back_as_the_web_stores_them"
  # Test: src-tauri/src/services/chart_prefs_service.rs "a_value_over_a_megabyte_is_refused_by_key"
  @FR-CHT-32
  Scenario: An API client keeps its chart preferences
    Given an API client saved a theme and a layout
    When it later saves the theme alone
    Then both are read back, with the new theme
    And a value over 1 MB is refused, naming its key

  # Source: src/lib/trading/openscriptFiles.ts
  # Test: src/lib/trading/openscriptFiles.test.ts "an error means not ok, even though the emitter produced a program"
  # Test: src/lib/trading/openscriptFiles.test.ts "the source line quoted is the line the diagnostic names"
  @FR-CHT-33
  Scenario: A script with a wrong name in it
    Given a script that uses a name OpenScript does not know
    When the trader compiles it
    Then the console shows the error with its line
    And the script does not run

  # Source: src-tauri/src/trading/scripts.rs
  # Test: src-tauri/tests/it/trading_files.rs "openscript_files_round_trip_with_their_program"
  @FR-CHT-34
  Scenario: The saved program always belongs to the saved text
    Given a script is saved with its program
    When a save arrives whose program was compiled from another text
    Then it is refused
    And the script and program saved before stay

  # Source: src/lib/trading/openscriptDrafts.ts
  # Test: src/components/trading/ScriptPanel.editing.test.tsx "survives the panel closing and opening again"
  # Test: src/lib/trading/openscriptDrafts.test.ts "carries a draft over a reload, which is the page forgetting its own copy"
  # Test: src/components/trading/ScriptPanel.editing.test.tsx "is thrown away only after the panel asks, and the saved copy comes back"
  @FR-CHT-35
  Scenario: Unsaved script edits are not lost
    Given the trader changed a script and did not save it
    When the trader closes the Scripts panel, reloads the page and opens it again
    Then the changed text is there
    When the trader throws the changes away
    Then the panel asks first, and the saved text comes back

  # Source: src/lib/trading/backtestRun.ts
  # Test: src/lib/trading/backtestOffThread.test.ts "runs on the worker when there is one, and not on the page as well"
  # Test: src/lib/trading/backtestRun.test.ts "refuses a range past the ceiling, naming the count"
  # Test: src/lib/trading/backtestRun.test.ts "refuses a range with no bars in it rather than reporting an empty run"
  # Test: src/lib/trading/backtestRun.test.ts "refuses a study, because only a strategy has trades"
  @FR-CHT-36
  Scenario Outline: Running a backtest
    When the trader backtests <what>
    Then <result>

    Examples:
      | what                                     | result                                             |
      | a strategy over three months             | it runs in the background and the result is shown  |
      | a strategy over a range of 100,001 bars  | it is refused, naming the number of bars           |
      | a strategy over a range without any bars | it says that there are no bars                     |
      | a study                                  | it is refused, because only a strategy has trades  |

  # Source: src/lib/trading/backtestRun.ts
  # Test: src/lib/trading/backtestRun.test.ts "reads the stored tick and lot size, and says it did not fall back"
  # Test: src/lib/trading/backtestRun.test.ts "falls back on an instrument the platform has no row for, and records that"
  # Test: src/lib/trading/backtestRun.test.ts "states the interval, the zone, the session and the rest of the facts"
  @FR-CHT-37
  Scenario: A backtest uses the contract's own sizes
    Given the symbol master knows the lot size and tick size of a future
    When a strategy is backtested on it
    Then those sizes and the exchange's session are used
    And for an instrument the master does not know, the result says that the sizes were assumed

  # Source: src/lib/trading/backtestFaults.ts
  # Test: src/lib/trading/backtestFaults.test.ts "are refused %s, before any history is read"
  # Test: src/lib/trading/backtestFaults.test.ts "is refused where the script or an input turns it on"
  # Test: src/lib/trading/backtestFaults.test.ts "is refused where %s closes the position"
  # Test: src/lib/trading/backtestFaults.test.ts "shows nothing where a sell stands in for the close, in lots of %i"
  # Test: src/lib/trading/backtestFaults.test.ts "is refused as %s, before any history is read"
  # Test: src/lib/trading/backtestFaults.test.ts "is refused in %s for a word nobody knows"
  @FR-CHT-38
  Scenario Outline: A strategy whose figures would be wrong is not backtested
    When the trader backtests a strategy that <what>
    Then no figure is shown
    And the panel says why, and <what to write instead>

    Examples:
      | what                                              | what to write instead                                       |
      | sets a stop or a target with order.bracket()      | how to check both on every bar and close on them            |
      | has closeOnSessionEnd = true                      | a window to hold the position in that ends before the day   |
      | closes a position of 2 lots of 65 with close()    | to count in units, with qty = 130                           |
      | sells what it holds in lots                       | to count in units                                           |
      | sends a stop and a limit in one order             | to send the stop alone                                      |
      | reads its commissionType from an input, misspelt  | the words it takes                                          |

  # Source: src/lib/trading/terminal.ts
  # Test: src/lib/trading/terminalModeSwitch.test.ts "does not draw the old mode's position when its answer arrives late"
  # Test: src/lib/trading/terminalModeSwitch.test.ts "sends nothing for a position of the other mode, and says so"
  @FR-CHT-07
  Scenario: A sandbox position is never closed with a real order
    Given the chart shows a sandbox position in Analyzer mode
    When the trader switches to Live
    Then the sandbox position leaves the chart
    And closing it from the chart sends no order
