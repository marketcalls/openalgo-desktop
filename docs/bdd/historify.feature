Feature: Historify
  A trader keeps price history on the computer: downloaded from the broker,
  brought up to date on a schedule, charted and exported, and still there
  after a crash.

  Background:
    Given the trader is signed in
    And a broker is connected

  # Watchlist

  # Source: src-tauri/src/historify/symbol_resolution.rs
  # Test: src-tauri/tests/it/historify/symbol_resolution.rs "single_add_stores_the_master_contract_symbol"
  # Test: src-tauri/tests/it/historify/symbol_resolution.rs "bulk_add_stores_master_contract_symbols_and_reports_every_refusal"
  @FR-HIS-01
  Scenario Outline: A symbol is stored under its exchange name
    When the trader adds <typed> on NSE to the Historify watchlist
    Then it is stored as <stored>
    And the trader is told of the new name

    Examples:
      | typed      | stored     |
      | BAJAJ_AUTO | BAJAJ-AUTO |
      | M_M        | M&M        |
      | J_KBANK    | J&KBANK    |

  # Source: src/pages/Historify.tsx
  # Test: src/pages/Historify.test.tsx "keeps the symbols that were not added, each with its reason"
  # Test: src/pages/Historify.test.tsx "closes when every symbol was added and names the ones renamed"
  @FR-HIS-02 @FR-HIS-03
  Scenario: Refused symbols stay in the box
    When the trader pastes five symbols into Bulk Add and two are not known
    Then the known ones are added
    And the box stays open with only the two refused symbols
    And each has its reason beside it

  # Source: src-tauri/src/historify/service.rs
  # Test: src-tauri/tests/it/historify/symbol_resolution.rs "a_failed_write_is_reported_as_an_error_not_a_symbol"
  @FR-HIS-02
  Scenario: A failed save is an error, not a refused symbol
    Given the Historify store is not available
    When the trader adds RELIANCE
    Then the answer is an error
    And it does not count RELIANCE as a refused symbol

  # Downloads

  # Source: src-tauri/src/historify/interval.rs
  # Test: src-tauri/tests/it/historify.rs "failed_items_are_retried_once_and_completion_is_exactly_once"
  @FR-HIS-04
  Scenario: Only 1 minute and daily candles are downloaded
    When a download of 5 minute candles is asked for
    Then it fails and says only 1m and D can be downloaded
    And it says 5m is computed from 1m

  # Source: src-tauri/src/historify/source.rs
  # Test: src-tauri/tests/it/historify.rs "downloads_need_a_connected_broker"
  @FR-HIS-05
  Scenario: A download needs a broker
    Given no broker is connected
    When the trader starts a download
    Then it is refused and the message says to sign in to the broker

  # Source: src-tauri/src/historify/jobs/processor.rs
  # Test: src-tauri/tests/it/historify.rs "job_emits_progress_and_completes_like_the_web"
  @FR-HIS-06
  Scenario: The trader watches a download go on
    When the trader downloads SBIN, INFY and TCS
    Then the page shows progress after each symbol, up to 100 percent
    And the job ends as completed with three symbols in the catalog

  # Source: src-tauri/src/historify/jobs/mod.rs
  # Test: src-tauri/tests/it/historify.rs "failed_items_are_retried_once_and_completion_is_exactly_once"
  @FR-HIS-06 @FR-HIS-07
  Scenario: Only the failed symbols are tried again
    Given a job ended with errors because the broker login had expired
    When the trader presses Retry twice in a row
    Then one retry starts and the second is refused
    And each failed symbol is downloaded once more
    And a job without failed symbols has nothing to retry

  # Source: src-tauri/src/historify/jobs/processor.rs
  # Test: src-tauri/tests/it/historify.rs "pause_and_resume_hold_the_job_between_symbols"
  @FR-HIS-08
  Scenario: A paused job waits
    Given a job of three symbols is downloading the first
    When the trader pauses it
    Then the first symbol finishes and the second does not start
    When the trader resumes it
    Then the other two are downloaded, each once

  # Source: src-tauri/src/historify/jobs/mod.rs
  # Test: src-tauri/tests/it/historify.rs "cancel_stops_the_task_and_leaves_nothing_open"
  # Test: src-tauri/src/historify/db/mod.rs "cancel_only_reaches_an_open_job"
  @FR-HIS-09
  Scenario: Cancel ends a job at once
    Given a job is downloading SBIN
    When the trader cancels it
    Then the job is cancelled
    And SBIN is not marked as downloaded
    And a job that has already ended cannot be cancelled

  # Source: src-tauri/src/historify/jobs/mod.rs
  # Test: src-tauri/tests/it/historify.rs "concurrency_is_bounded_across_jobs"
  @FR-HIS-10
  Scenario: Many jobs take turns
    Given two jobs may download at a time and five are started
    When the trader looks at the list
    Then two are running and three wait
    And a waiting one can be cancelled before it starts

  # Source: src-tauri/src/historify/jobs/processor.rs
  # Test: src-tauri/tests/it/historify.rs "incremental_downloads_only_what_is_missing"
  @FR-HIS-11
  Scenario: An incremental download fetches what is missing at both ends
    Given daily candles of SBIN are stored from 1 to 10 January 2024
    When an incremental download asks for 1 to 10 January
    Then SBIN is skipped because its data covers the range
    When an incremental download asks for 25 December to 15 January
    Then the broker is asked for 25 to 31 December and for 11 to 15 January

  # Source: src-tauri/src/historify/jobs/processor.rs
  # Test: src-tauri/tests/it/historify.rs "days_the_plan_does_not_hold_do_not_keep_the_new_days_out"
  @FR-HIS-11
  Scenario: The plan does not hold the days before those stored
    Given SBIN is stored from 1 to 10 January 2024 and the broker's plan starts on 1 January 2024
    When an incremental download asks for 1 January 2015 to 15 January 2024
    Then the days from 11 to 15 January are downloaded
    And the job says that the older days were not, and why

  # Source: src-tauri/src/historify/db/mod.rs
  # Test: src-tauri/src/historify/db/mod.rs "upsert_keeps_last_duplicate_and_refreshes_catalog"
  @FR-HIS-12
  Scenario: The same candle is stored once
    Given a candle of SBIN is stored
    When it is downloaded again with a new close
    Then there is still one candle, with the new close
    And the catalog counts it once

  # Schedules

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "daily_schedule_fires_across_days_and_skips_late_misfires"
  # Test: src-tauri/src/historify/scheduler.rs "daily_trigger_crosses_days_in_ist"
  @FR-HIS-13
  Scenario: A daily schedule brings the watchlist up to date
    Given SBIN and INFY are in the Historify watchlist
    And a daily schedule at 15:45 IST looks back 3 days
    When it is 15:45 IST on 7 October
    Then both symbols are downloaded incrementally from 4 to 7 October
    And the next run is 15:45 IST on 8 October

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "daily_schedule_fires_across_days_and_skips_late_misfires"
  # Test: src-tauri/tests/it/historify.rs "interval_schedule_restores_after_restart_with_misfire_rules"
  @FR-HIS-14
  Scenario Outline: A late run is made once or skipped
    Given a schedule was due at 10:15 IST while OpenAlgo was closed
    When OpenAlgo opens at <opened> IST
    Then the run is <result>

    Examples:
      | opened | result                                |
      | 10:18  | made once                             |
      | 11:40  | skipped, and the next one is at 11:45 |

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "scheduled_runs_do_not_overlap_and_report_missing_symbols"
  @FR-HIS-15
  Scenario: A run in progress is not started again
    Given a scheduled download is running
    When the trader triggers the same schedule
    Then no second download starts

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "scheduled_runs_do_not_overlap_and_report_missing_symbols"
  @FR-HIS-16
  Scenario Outline: A run that could not download says why
    Given <condition>
    When the schedule runs
    Then nothing is downloaded
    And its last run says <reason>

    Examples:
      | condition                         | reason            |
      | the Historify watchlist is empty  | no symbols        |
      | no broker is connected            | no broker session |

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "interval_schedule_restores_after_restart_with_misfire_rules"
  @FR-HIS-17
  Scenario: A paused schedule does not run
    Given a schedule runs every 15 minutes from 10:00 IST
    When the trader pauses it and resumes it at 12:01 IST
    Then it did not run in between
    And its next run is 12:15 IST
    When the trader disables it and triggers it
    Then nothing is downloaded

  # Source: src-tauri/src/historify/scheduler.rs
  # Test: src-tauri/tests/it/historify.rs "due_schedules_dispatch_while_the_store_is_busy"
  @FR-HIS-18
  Scenario: A busy store does not delay the schedules
    Given a large import is being saved
    And two schedules are due at 15:45 IST
    When it is 15:45 IST
    Then both start at once
    And a restart does not make the same run again

  # Timeframes and charts

  # Source: src-tauri/src/historify/db/mod.rs
  # Test: src-tauri/src/historify/db/mod.rs "intraday_aggregation_aligns_to_the_open"
  # Test: src-tauri/src/historify/db/mod.rs "intraday_aggregation_resets_at_each_session"
  @FR-HIS-19
  Scenario: Intraday candles start at the open
    Given 1 minute candles of SBIN are stored from 09:15 IST
    When the trader charts 5 minutes
    Then the first candle covers 09:15 to 09:20
    And the next day starts a new candle at 09:15

  # Source: src-tauri/src/historify/db/mod.rs
  # Test: src-tauri/src/historify/db/mod.rs "weekly_aggregation_uses_ist_calendar"
  # Test: src-tauri/src/historify/db/mod.rs "seven_month_candle_crosses_the_year"
  # Test: src-tauri/src/historify/db/mod.rs "two_week_candle_does_not_restart_at_new_year"
  @FR-HIS-20
  Scenario: Longer candles follow the Indian calendar
    Given daily candles are stored over the turn of a year
    When the trader charts weeks
    Then each candle starts on a Monday in India
    When the trader charts two weeks or seven months
    Then the candle over the new year is one candle, not two

  # Source: src/lib/historify/intervals.ts
  # Test: src/lib/historify/intervals.test.ts "charts nothing above daily from a symbol downloaded at 1m only"
  # Test: src/lib/historify/intervals.test.ts "charts nothing intraday from a symbol downloaded at D only"
  # Test: src/lib/historify/intervals.test.ts "names the missing download and the next action, not the mechanism"
  @FR-HIS-21
  Scenario Outline: A chart says which download is missing
    Given only <stored> candles of a symbol are stored
    When the trader asks for <timeframe>
    Then the page says that <needed> data has to be downloaded

    Examples:
      | stored   | timeframe | needed   |
      | 1 minute | weekly    | daily    |
      | daily    | 5 minutes | 1 minute |

  # Source: src/lib/chart/feeds/historifyFeed.ts
  # Test: src/lib/chart/feeds/historifyFeed.test.ts "implements no subscription, so a chart on it cannot go live"
  # Test: src/lib/historify/timeframes.test.ts "stops paging at the actual stored horizon and never subscribes to a live feed"
  @FR-HIS-22
  Scenario: A Historify chart stays with what is stored
    Given the market is open
    When the trader charts a stored symbol in Historify
    Then the last candle is the last one stored
    And no live price moves it

  # Source: src-tauri/src/historify/service.rs
  # Test: src-tauri/tests/it/historify.rs "watchlist_catalog_data_and_utility_routes_answer_in_the_web_shapes"
  # Test: src-tauri/src/server/tests/api_parity.rs "history_from_historify_needs_no_broker_session"
  @FR-HIS-23
  Scenario: The history API reads the store
    Given daily candles of SBIN are stored and INFY's are not
    When weekly candles of SBIN are asked for with source db
    Then they are answered from the store, also without a broker
    When INFY is asked for
    Then the answer says to download it first using Historify

  # Import and export

  # Source: src-tauri/src/historify/export.rs
  # Source: src-tauri/src/historify/import.rs
  # Test: src-tauri/tests/it/historify.rs "csv_zip_and_parquet_exports_import_back_unchanged"
  @FR-HIS-24 @FR-HIS-25
  Scenario Outline: An export comes back unchanged
    Given 30 candles of 1 minute are stored for SBIN
    When the trader exports them as <format> and imports the file as a new symbol
    Then the new symbol has the same 30 candles

    Examples:
      | format        |
      | CSV in a ZIP  |
      | Parquet       |

  # Source: src-tauri/src/historify/export.rs
  # Test: src-tauri/tests/it/historify.rs "upload_sample_and_export_download_routes"
  @FR-HIS-24 @FR-HIS-26
  Scenario: An export is handed out once
    When the trader exports daily candles as CSV and downloads the file
    Then the file has one line for each candle, below a heading
    When the same download is asked for again
    Then the export is not found
    And closing OpenAlgo leaves no export file behind

  # Source: src-tauri/src/historify/import.rs
  # Test: src-tauri/tests/it/historify.rs "sample_files_and_web_style_csvs_import"
  # Test: src-tauri/src/historify/import.rs "text_times_are_ist_unless_zoned"
  @FR-HIS-27
  Scenario Outline: An import says what is wrong with a file
    When the trader imports a CSV file with <content>
    Then <result>

    Examples:
      | content                           | result                                          |
      | no low, close and volume columns  | it is refused and the three columns are named   |
      | no date or time column            | it is refused and says which column it needs    |
      | a heading and no rows             | it is refused as empty                          |
      | one row whose price is not a number | the other rows are stored without it          |
      | the time 09:15 without a zone     | the candle is stored at 09:15 IST               |

  # Storage and crash safety

  # Source: src-tauri/src/db/duckdb/mod.rs
  # Test: src-tauri/src/db/duckdb/mod.rs "failed_mutation_rolls_back"
  # Test: src-tauri/src/db/duckdb/mod.rs "a_clean_close_checkpoints_the_wal"
  @FR-HIS-28
  Scenario: A change is saved whole or not at all
    When a change to the store fails half way
    Then nothing of it is stored
    When OpenAlgo is closed after a change that worked
    Then the change is in the database file

  # Source: src-tauri/src/historify/jobs/processor.rs
  # Test: src-tauri/tests/it/historify.rs "a_job_interrupted_by_shutdown_resumes_after_restart"
  # Test: src-tauri/tests/it/historify.rs "shutdown_with_a_paused_job_leaves_no_task_or_connection"
  @FR-HIS-29
  Scenario: A download goes on after a restart
    Given two of four symbols are saved when OpenAlgo is closed
    When OpenAlgo is opened again
    Then the job is paused with two symbols left
    When the trader resumes it
    Then only the other two are downloaded

  # Source: src-tauri/src/db/duckdb/mod.rs
  # Source: src-tauri/src/state.rs
  # Test: src-tauri/src/db/duckdb/mod.rs "an_unreplayable_wal_is_moved_aside_and_kept"
  # Test: src-tauri/src/state.rs "historify_recovery_is_raised_as_a_health_alert_in_trader_words"
  @FR-HIS-30 @FR-HIS-31
  Scenario: Historify opens again after a crash
    Given OpenAlgo was killed and the last changes cannot be read back
    When OpenAlgo is opened again
    Then Historify opens with the data saved before them
    And the unreadable changes are kept in a file beside the database
    And the Health page says some unsaved changes could not be recovered

  # Source: src-tauri/src/db/duckdb/migrations.rs
  # Test: src-tauri/src/db/duckdb/mod.rs "a_crash_right_after_the_migrations_leaves_an_openable_store"
  @FR-HIS-30
  Scenario: A crash during an upgrade leaves a store that opens
    Given OpenAlgo was killed right after it upgraded the store
    When OpenAlgo is opened again
    Then the watchlist is there

  # Source: src-tauri/src/db/duckdb/recovery.rs
  # Source: src-tauri/src/state.rs
  # Test: src-tauri/src/db/duckdb/recovery/tests.rs "a_damaged_file_is_set_aside_and_an_empty_store_opens"
  # Test: src-tauri/src/db/duckdb/recovery/tests.rs "a_file_that_is_not_damaged_is_never_moved"
  # Test: src-tauri/tests/it/data_upgrade.rs "a_damaged_historify_file_does_not_stop_the_app"
  @FR-HIS-32
  Scenario: A damaged Historify file does not stop OpenAlgo
    Given `historify.duckdb` is damaged
    When OpenAlgo is opened
    Then OpenAlgo opens with an empty Historify
    And the damaged file is kept in the data folder under another name
    And the Health page names that file and says what to do

  # Source: src-tauri/src/db/duckdb/mod.rs
  # Test: src-tauri/src/db/duckdb/recovery/tests.rs "a_damaged_file_goes_back_when_no_empty_store_opens"
  @FR-HIS-32
  Scenario: The disk is full when a damaged Historify file is set aside
    Given `historify.duckdb` is damaged and the disk is full
    When OpenAlgo is opened
    Then the damaged file is put back where it was
    And the next start finds the damage again and says so

  # Source: src-tauri/src/db/duckdb/migrations.rs
  # Test: src-tauri/tests/it/historify.rs "desktop_v1_file_is_converted_to_the_web_schema_with_its_rows"
  # Test: src-tauri/tests/it/historify.rs "web_created_file_is_left_as_is_and_lagging_sequences_advance"
  @FR-HIS-33
  Scenario Outline: An older store opens with its data
    Given a store written by <writer>
    When OpenAlgo opens it
    Then its watchlist and candles are there

    Examples:
      | writer                            |
      | the first versions of the desktop |
      | OpenAlgo web                      |

  # Source: src-tauri/src/server/routes/historify/mod.rs
  # Test: src-tauri/tests/it/historify.rs "every_route_requires_the_user_and_writes_require_csrf"
  @FR-HIS-34
  Scenario: Historify is for the signed-in trader
    When Historify is asked for without a signed-in session
    Then the request is refused
    When a signed-in session sends a change without the page's token
    Then the change is refused
