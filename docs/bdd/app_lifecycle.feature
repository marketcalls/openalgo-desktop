Feature: Starting, quitting, sleeping and updating
  The app runs all day on the trader's computer, says what it stops when it
  closes, and never loses data to an update.

  # Source: .github/workflows/install-smoke.yml
  # Test: .github/workflows/install-smoke.yml "Launch the installed app, create the account and sign in"
  # Test: .github/workflows/install-smoke.yml "Start the app (window and all), create the account and sign in"
  @FR-APP-01 @desktop
  Scenario Outline: A trader installs OpenAlgo on a supported system
    Given a computer with <system> that never ran OpenAlgo
    When the trader installs <file> and starts the app
    Then its window opens
    And the trader creates the account and signs in

    Examples:
      | system                | file                |
      | Windows (x64)         | the x64 setup       |
      | Windows 11 (ARM64)    | the ARM64 setup     |
      | macOS (Apple Silicon) | the .dmg            |
      | Ubuntu 22.04 (x64)    | the .deb            |
      | Ubuntu 22.04 (ARM64)  | the .deb for ARM64  |

  # Source: .github/workflows/install-smoke.yml
  # Test: .github/workflows/install-smoke.yml "Both apps start on the oldest macOS they claim"
  @FR-APP-01 @desktop
  Scenario: The Mac apps are built for the oldest macOS they claim
    Given the Apple Silicon and the Intel app of a release
    When each is checked before the release
    Then neither needs a newer macOS than the README says

  # Source: src-tauri/tauri.conf.json
  # Test: scripts/ci/test_check_macos_min.py "test_no_macos_that_shows_a_blank_window_is_claimed"
  # Test: scripts/ci/test_check_macos_min.py "test_an_info_plist_that_lets_an_older_macos_in_is_refused"
  @FR-APP-36 @desktop
  Scenario: A Mac that cannot show OpenAlgo's pages
    Given a Mac with macOS 12, or with 13.0 to 13.2
    When the trader opens OpenAlgo Desktop
    Then macOS says that the app needs a newer version, in place of a blank window

  # Source: src-tauri/src/config.rs
  # Test: src/pages/settings/ServerSettings.test.tsx "accepts the shipped defaults"
  # Test: src-tauri/tests/it/webui_settings.rs "server_settings_read_save_and_refuse"
  @FR-APP-02 @desktop
  Scenario: A new installation listens on this computer only
    Given a new installation
    When the trader opens Server Settings
    Then access from other devices is off

  # Source: src-tauri/src/server/mod.rs
  # Test: src-tauri/src/server/tests.rs "port_in_use_is_reported_for_the_trader_and_stop_releases_the_port"
  @FR-APP-03 @FR-APP-10
  Scenario: The app's port is taken
    Given another program holds the app's port
    When OpenAlgo starts
    Then the trader is told that the port is already used by another program
    When that program is closed and the trader tries again
    Then OpenAlgo starts on the same port
    And the port is free again once OpenAlgo stops

  # Source: src-tauri/src/server/mod.rs
  # Test: src-tauri/src/server/tests/server_status.rs "each_bind_failure_is_told_with_its_cause_and_fix"
  @FR-APP-03 @desktop
  Scenario: Windows has reserved the port
    Given Windows keeps port 5000 for its own use
    When OpenAlgo starts
    Then the message says that Windows has reserved the port
    And it names another port to try and the broker redirect URL that goes with it

  # Source: src/pages/settings/ServerSettings.tsx
  # Test: src/pages/settings/ServerSettings.test.tsx "shows a taken market data port with its cause and fix"
  @FR-APP-03 @desktop
  Scenario: The market data port is taken
    Given another program holds port 8765
    When the trader opens Server Settings
    Then the page says "Live market data is not running" and why

  # Source: src-tauri/src/server/routes/settings.rs
  # Test: src-tauri/tests/it/webui_settings.rs "server_settings_read_save_and_refuse"
  @FR-APP-04 @desktop
  Scenario Outline: A port that cannot work is refused
    Given the trader is on Server Settings
    When they save <ports>
    Then nothing is saved and the reason names <reason>

    Examples:
      | ports                                   | reason             |
      | app port 80                             | the range from 1024 |
      | the same port for the app and the feed  | different ports    |
      | a port another program holds            | the program's hold |

  # Source: src-tauri/src/server/routes/settings.rs
  # Test: src-tauri/src/server/routes/settings.rs "the_answer_separates_what_applies_now_from_after_a_restart"
  @FR-APP-05 @desktop
  Scenario: A new feed port works without a restart
    Given OpenAlgo runs on its usual ports
    When the trader saves another feed port
    Then the feed moves within a few seconds and no restart is asked for
    When they save another app port
    Then they are told it changes when they restart OpenAlgo

  # Source: src/pages/settings/ServerSettings.tsx
  # Test: src/pages/settings/ServerSettings.test.tsx "switches loopback hosts to all interfaces when LAN access is turned on, and saves"
  # Test: src/pages/settings/ServerSettings.test.tsx "says traffic to other devices is not encrypted when LAN access is on"
  # Test: src-tauri/tests/it/webui_settings.rs "lan_toggle_binds_all_interfaces"
  @FR-APP-06 @desktop
  Scenario: Opening OpenAlgo to the home network
    Given access from other devices is off
    When the trader turns it on
    Then the page says that anyone on the network can reach OpenAlgo
    And that the traffic is not encrypted
    When they save
    Then both ports are set to listen on the network

  # Source: src/components/desktop/ServerStatusCard.tsx
  # Test: src/components/desktop/ServerStatusCard.test.tsx "shows each part with its real state and what to do about a problem"
  # Test: src-tauri/src/server/tests/server_status.rs "server_status_shows_each_part_with_its_real_state"
  @FR-APP-07
  Scenario: Server Status tells the truth about each part
    Given the app runs, the feed's port is taken and no broker is signed in
    When the trader opens Server Status
    Then App and API shows Running with its address
    And Market data server shows "Port in use" with the reason
    And Broker market data shows "Not signed in"

  # Source: src-tauri/src/services/lifecycle/quit.rs
  # Test: src-tauri/tests/it/webui_update.rs "quitting_names_the_protection_that_stops"
  # Test: src-tauri/src/services/update/warning.rs "the_quit_warning_names_what_stops_and_that_the_keys_lock"
  @FR-APP-08 @desktop
  Scenario: Closing the window while a Live stop is watched
    Given a Live position with a scalping stop or target
    When the trader closes the window
    Then OpenAlgo asks first and names that position
    And it says that the keys lock until the next sign-in

  # Source: src-tauri/src/services/lifecycle/quit.rs
  # Test: src-tauri/tests/it/lifecycle.rs "quitting_names_the_strategies_waiting_for_alerts"
  # Test: src-tauri/src/services/lifecycle/quit.rs "quitting_names_the_active_flow_workflows"
  @FR-APP-08 @desktop
  Scenario: Closing the window while strategies wait for alerts
    Given nothing is open, and strategies and workflows that wait for alerts
    When the trader closes the window
    Then OpenAlgo names them and says their alerts are refused until the next sign-in

  # Source: src-tauri/src/services/lifecycle/quit.rs
  # Test: src-tauri/tests/it/webui_update.rs "quitting_names_the_protection_that_stops"
  @FR-APP-08 @desktop
  Scenario: Closing the window with nothing running
    Given nothing runs and nothing waits
    When the trader closes the window
    Then OpenAlgo quits without asking

  # Source: src-tauri/src/services/lifecycle/quit.rs
  # Test: src-tauri/src/services/lifecycle/quit.rs "one_check_at_a_time_and_a_kept_window_asks_again"
  @FR-APP-09 @desktop
  Scenario: The question is asked once at a time
    Given OpenAlgo is asking whether to quit
    When the trader closes the window again
    Then no second question opens
    When they choose Keep OpenAlgo Open and later close the window
    Then OpenAlgo asks again

  # Source: src-tauri/src/startup.rs
  # Test: src-tauri/src/server/tests.rs "shutdown_stops_owned_tasks_and_the_bus"
  @FR-APP-10
  Scenario: Quitting leaves nothing running
    Given OpenAlgo with its background tasks running
    When it stops
    Then every background task has ended

  # Source: src-tauri/src/services/lifecycle/wake.rs
  # Test: src-tauri/src/services/lifecycle/wake.rs "an_hour_asleep_is_a_wake_under_either_clock_model"
  # Test: src-tauri/tests/it/lifecycle.rs "the_watch_notices_the_wall_clock_running_ahead"
  # Test: src-tauri/tests/it/lifecycle.rs "the_watch_notices_a_sleep_the_monotonic_clock_counts"
  @FR-APP-11
  Scenario Outline: The app notices that the computer slept
    Given OpenAlgo open on a <system> laptop
    When the lid was closed for an hour
    Then OpenAlgo notices the wake at its next look, a second later

    Examples:
      | system  |
      | macOS   |
      | Linux   |
      | Windows |

  # Source: src-tauri/src/services/lifecycle/wake.rs
  # Test: src-tauri/tests/it/lifecycle.rs "a_wake_reconnects_the_feed_and_asks_for_an_order_pass"
  @FR-APP-12
  Scenario: After a wake prices and orders are brought up to date
    Given a broker session with its feed connected
    When the computer wakes after an hour
    Then the feed reconnects at once, without waiting for it to look dead
    And the orders are checked with the broker

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/src/db/upgrade.rs "a_second_copy_of_the_app_is_refused_while_the_first_holds_the_folder"
  @FR-APP-13
  Scenario: A second copy does not open the same data
    Given OpenAlgo is running
    When a second copy starts on the same data folder
    Then it is refused and says that OpenAlgo is already running

  # Source: src-tauri/src/security/fsperm.rs
  # Test: src-tauri/src/security/fsperm.rs "dir_and_file_modes"
  @FR-APP-14
  Scenario: Other users of the computer cannot read the data
    Given a Mac or Linux computer with several users
    When OpenAlgo creates its data folder and files
    Then only their owner can read them

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/tests/it/data_upgrade.rs "an_upgrade_backs_up_every_store_and_keeps_no_copy_once_open"
  # Test: src-tauri/src/db/upgrade.rs "an_upgrade_backs_up_every_store_before_the_open_then_deletes_the_backup"
  @FR-APP-15 @FR-APP-17
  Scenario: An upgrade makes a copy first and deletes it when all is well
    Given data that version 1.0.0 opened last
    When version 1.1.0 starts
    Then every database is copied before anything is changed
    And the copy is deleted once the new version has opened the data

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/src/db/upgrade.rs "a_backup_that_cannot_be_made_stops_the_upgrade_before_any_change"
  # Test: src-tauri/src/db/upgrade.rs "a_crash_mid_backup_is_safe"
  @FR-APP-15
  Scenario: No copy, no upgrade
    Given data of an older version and a copy that cannot be made
    When the new version starts
    Then it stops before changing anything and says so
    And a copy cut short by a crash is never used

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/tests/it/data_upgrade.rs "a_failed_migration_puts_the_backup_back_and_keeps_the_old_version"
  # Test: src-tauri/src/db/upgrade.rs "a_failed_migration_puts_every_store_back_from_that_starts_backup"
  @FR-APP-16
  Scenario: An upgrade that fails is undone
    Given data that version 1.0.0 opened last
    When version 1.1.0 starts and cannot update a database
    Then every database is as it was before
    And the start-up page says that the data was put back
    And version 1.0.0 still opens it

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/tests/it/data_upgrade.rs "no_backup_survives_a_deleting_action"
  # Test: src-tauri/src/db/upgrade.rs "no_backup_outlives_a_successful_open"
  @FR-APP-17
  Scenario Outline: What the trader deletes is in no old copy
    Given a copy from an earlier start that could not be deleted then
    When <action>
    Then that copy is deleted too

    Examples:
      | action                                    |
      | the trader forgets a broker               |
      | the broker session ends, also at 03:00 IST |
      | the trader starts fresh                   |
      | the account is reset                      |

  # Source: src-tauri/src/db/upgrade.rs
  # Test: src-tauri/tests/it/data_upgrade.rs "a_folder_written_by_a_newer_version_is_refused_before_anything_opens"
  # Test: src-tauri/src/commands/mod.rs "a_refused_data_folder_reaches_the_start_up_page"
  @FR-APP-18
  Scenario: Going back to an older version is refused
    Given data that version 1.2.0 opened last
    When version 1.1.0 starts
    Then the start-up page says that the data was opened by a newer version
    And not one file has changed

  # Source: src-tauri/src/services/update/service.rs
  # Test: src-tauri/tests/it/webui_update.rs "a_check_offers_the_update_and_nothing_downloads_before_update"
  # Test: src/components/desktop/UpdateNotice.test.tsx "offers a newer version in the header badge and shows its release notes"
  @FR-APP-19 @desktop
  Scenario: A new release is announced, not installed
    Given a newer release than the trader's copy
    When OpenAlgo checks for updates
    Then the header offers the new version and opens its release notes
    And nothing is downloaded until the trader chooses Update

  # Source: src/components/layout/UpdateBadge.tsx
  # Test: src/pages/Trading.test.tsx "announces a newer version in its own header"
  # Test: src/pages/flow/FlowEditor.test.tsx "announces a newer version in its own header"
  # Test: src/pages/Playground.test.tsx "announces a newer version in its own header"
  # Test: src/pages/Historify.test.tsx "announces a newer version in its own header"
  @FR-APP-19 @desktop
  Scenario Outline: A page with its own header announces a new release too
    Given a newer release than the trader's copy
    When the trader works on <page>
    Then its header offers the new version beside the account controls

    Examples:
      | page                    |
      | the charting terminal   |
      | the Flow editor         |
      | the Playground          |
      | Historify               |

  # Source: src-tauri/src/updater.rs
  # Test: src-tauri/src/updater.rs "a_signed_update_is_offered_downloaded_and_verified"
  # Test: src-tauri/src/updater.rs "the_shipped_config_pins_the_maintainers_key_and_address"
  @FR-APP-20 @desktop
  Scenario: A genuine update is accepted
    Given an update signed with the maintainer's key
    When the trader chooses Update
    Then it is downloaded and its signature is checked before it is installed

  # Source: src-tauri/src/updater.rs
  # Test: src-tauri/src/updater.rs "a_tampered_download_fails_its_signature_check"
  # Test: src-tauri/src/updater.rs "a_signature_from_another_key_is_refused"
  # Test: src-tauri/src/updater.rs "a_signature_made_for_another_version_is_refused"
  @FR-APP-20 @desktop
  Scenario Outline: An update that is not genuine is refused
    Given an update that <problem>
    When the trader chooses Update
    Then it is not installed and nothing of it is kept

    Examples:
      | problem                               |
      | was changed after it was signed       |
      | is signed with another key            |
      | was signed for another version        |

  # Source: src-tauri/src/services/update/release.rs
  # Test: src-tauri/src/updater.rs "the_same_an_older_or_a_prerelease_version_is_not_offered"
  # Test: src-tauri/src/services/update/release.rs "newer_follows_semver_precedence_and_keeps_stable_builds_on_stable"
  @FR-APP-21 @desktop
  Scenario: Only a newer release is offered
    Given a copy of a release
    When the update address names the same version, an older one or a pre-release
    Then nothing is offered

  # Source: src-tauri/src/services/update/service.rs
  # Test: src-tauri/tests/it/webui_update.rs "update_asks_first_while_live_trading_runs"
  # Test: src/components/desktop/UpdateNotice.test.tsx "asks again when new Live activity appeared before the restart"
  @FR-APP-22 @desktop
  Scenario: Updating while Live trading runs
    Given a Live position with a scalping stop or target
    When the trader chooses Update
    Then they are told what the restart would interrupt before anything is downloaded
    When they confirm and a stop is set on a second Live position during the download
    Then they are asked again before the restart

  # Source: src-tauri/src/services/update/warning.rs
  # Test: src-tauri/tests/it/webui_update.rs "sandbox_only_activity_gets_the_lighter_warning"
  @FR-APP-22 @desktop
  Scenario: Updating while only the sandbox is busy
    Given sandbox positions and no Live ones
    When the trader chooses Update
    Then the question says that nothing is sent to the broker

  # Source: src-tauri/src/services/update/release.rs
  # Test: src-tauri/tests/it/webui_update.rs "a_deb_copy_is_told_about_the_update_and_never_installs_it"
  # Test: src/components/desktop/UpdateNotice.test.tsx "a .deb copy is told how to update and given the release page"
  @FR-APP-23 @desktop
  Scenario: A copy installed from a .deb
    Given a copy installed from a .deb package
    When a newer release is out
    Then the trader is told about it and how to install it
    And the button opens the release page

  # Source: src-tauri/src/server/routes/update.rs
  # Test: src-tauri/tests/it/webui_update.rs "update_routes_need_the_signed_in_user_and_the_csrf_token"
  # Test: src/components/desktop/UpdateNotice.test.tsx "a browser tab is pointed at the desktop window instead of an Update button"
  # Test: src-tauri/src/updater.rs "no_page_is_granted_the_update_plugin"
  @FR-APP-24 @desktop
  Scenario: Only the trader updates, and only in the app's window
    Given a newer release
    When a browser that is not signed in asks for it
    Then it is refused
    When the trader opens the notice in a browser tab
    Then it sends them to the OpenAlgo window instead of offering Update

  # Source: src-tauri/src/commands/downloads.rs
  # Test: src-tauri/examples/window_downloads.rs (run by ci.yml, "A page's file reaches the Downloads folder")
  @FR-APP-40 @desktop
  Scenario: An export in the Mac app is saved
    Given the OpenAlgo window on a Mac
    When the trader exports the order book, saves a chart as a picture and exports the logs
    Then each file is in the Downloads folder
    When macOS lets no more files into that folder and the trader exports again
    Then OpenAlgo says that the file could not be saved and where to allow it

  # Source: src-tauri/src/commands/downloads.rs
  # Test: src-tauri/src/commands/downloads.rs "no_other_page_in_the_window_saves_anything"
  @FR-APP-40 @desktop
  Scenario: A broker's sign-in page saves nothing
    Given a broker's sign-in page open in the OpenAlgo window on a Mac
    When that page starts a download
    Then no file is saved

  # Source: src/app/providers.tsx
  # Test: src/app/providers.test.tsx "a button acts at once, and not again when the internet is back"
  @FR-APP-41 @desktop
  Scenario: A button pressed without internet
    Given the computer has no internet
    When the trader presses Start on a strategy
    Then OpenAlgo gets the request at once
    When the internet is back
    Then nothing starts by itself
