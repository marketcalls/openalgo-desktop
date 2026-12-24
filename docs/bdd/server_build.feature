Feature: OpenAlgo on the trader's own server
  A trader runs OpenAlgo on a Linux server under their own domain, natively or
  in Docker, and only they can get in.

  # Source: src-tauri/src/headless/cli.rs
  # Test: src-tauri/src/headless/cli/tests.rs "every_command_needs_its_data_folder"
  @FR-SRV-01 @server
  Scenario Outline: A command without its data folder is refused
    Given a server with OpenAlgo installed
    When the operator runs "openalgo-server <command>" without a data folder
    Then it says "Give the data folder with --data <folder>."

    Examples:
      | command        |
      | serve          |
      | status         |
      | setup          |
      | reset          |
      | config show    |
      | setup-link     |
      | two-factor off |

  # Source: src-tauri/src/headless/cli.rs
  # Test: src-tauri/src/headless/cli/tests.rs "serve_defaults_to_the_shipped_ports_on_loopback"
  # Test: src-tauri/src/headless/cli/tests.rs "serve_beyond_loopback_needs_the_proxy_and_its_secret"
  @FR-SRV-02 @server
  Scenario: The server is not opened to the network by mistake
    Given no address on the command line
    When the server starts
    Then the app listens on 127.0.0.1:5000 and the feed on 127.0.0.1:8765
    When it is asked to listen on every address without its proxy and the proxy's secret
    Then it refuses and names both missing options

  # Source: src-tauri/src/headless/serve.rs
  # Test: src-tauri/tests/it/server_binary.rs "serves_locked_refuses_a_second_copy_and_stops_on_request"
  # Test: src-tauri/src/startup/tests.rs "the_server_opens_without_a_keychain"
  @FR-SRV-03 @FR-SRV-07 @server
  Scenario: A server starts locked and stops cleanly
    Given a new data folder
    When the server starts
    Then the API answers 503 until the trader signs in
    And its health check passes
    When a second server starts on the same folder
    Then it is refused with the reason
    When the first is asked to stop
    Then it stops cleanly and the folder is free again

  # Source: src-tauri/src/headless/cli.rs
  # Test: src-tauri/src/headless/cli/tests.rs "setup_and_reset_take_no_password_argument"
  # Test: src-tauri/tests/it/server_binary.rs "setup_and_reset_refuse_without_a_terminal"
  @FR-SRV-04 @server
  Scenario: A password never goes on the command line
    When the operator gives a password as an argument of setup or reset
    Then the command is refused
    When setup, reset or two-factor runs without a terminal
    Then it says that it asks for the password on the terminal and changes nothing

  # Source: src-tauri/src/headless/account.rs
  # Test: src-tauri/src/headless/account/tests.rs "setup_and_reset_refuse_while_a_server_holds_the_folder"
  # Test: src-tauri/src/headless/settings/tests.rs "refuses_while_a_server_has_the_folder_open"
  # Test: src-tauri/src/headless/settings/tests.rs "refuses_a_folder_of_another_user"
  @FR-SRV-05 @server
  Scenario Outline: An account or address command leaves data in use alone
    Given <state>
    When the operator runs <command>
    Then it is refused before anything is asked or changed

    Examples:
      | state                               | command |
      | a server running on the data folder | setup   |
      | a server running on the data folder | reset   |
      | a server running on the data folder | config  |
      | a data folder of another user       | config  |

  # Source: src-tauri/src/headless/settings.rs
  # Test: src-tauri/src/headless/settings/tests.rs "sets_and_shows_the_public_addresses_of_a_new_folder"
  # Test: src-tauri/src/headless/cli/tests.rs "config_sets_only_the_public_addresses"
  # Test: src-tauri/src/headless/settings/tests.rs "refuses_an_address_before_opening_anything"
  @FR-SRV-06 @server
  Scenario: The public addresses are set on the server
    Given a stopped instance
    When the operator sets host_server to https://algo.example.com
    And websocket_url to wss://algo.example.com/ws
    Then config show gives both back
    When they try to set another setting, or an address with a path
    Then it is refused and nothing changes

  # Source: src-tauri/src/headless/status.rs
  # Test: src-tauri/src/headless/status/tests.rs "nobody_answering_is_said_plainly"
  # Test: src-tauri/src/headless/status/tests.rs "the_healthcheck_fails_when_nobody_answers"
  # Test: server/ci/smoke-native.sh "openalgo-ctl status does not say the instance waits for a sign-in."
  @FR-SRV-07 @server
  Scenario: Status tells a locked server from a stopped one
    Given an instance that started and waits for its trader
    When the operator asks for its status
    Then it says "locked until you sign in"
    When the instance is stopped
    Then the status says that it is not answering and the health check fails

  # Source: src-tauri/src/headless/cli.rs
  # Test: src-tauri/src/headless/cli/tests.rs "mcp_passes_its_own_arguments_through"
  @FR-SRV-08 @server
  Scenario: The MCP command takes the desktop's arguments
    When a program starts "openalgo-server mcp --port 5500"
    Then the MCP server gets "--port 5500" as it was given

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-account-step.sh "the default install ends telling the trader to create the account now"
  # Test: src-tauri/src/server/tests/server_rules.rs "a_fresh_server_is_set_up_from_the_form_like_the_web"
  # Test: server/ci/account-checks.sh "a second form is refused; setup is closed"
  @FR-SRV-09 @server
  Scenario: The first visitor creates the account, once
    Given an install without a setup link
    When the installer ends
    Then it says to open "https://algo.example.com/setup" now, and that until then anyone who opens the site can create the account
    When the trader fills in the setup form
    Then the account is created
    And a second form from any browser is refused

  # Source: src-tauri/src/server/routes/setup_link.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "two_first_visitors_create_one_account"
  @FR-SRV-09 @server
  Scenario: Two first visitors create one account
    Given a fresh site without an account
    When two browsers send the setup form at the same moment
    Then exactly one account exists

  # Source: src-tauri/src/services/setup_link.rs
  # Test: src-tauri/src/server/tests/server_rules.rs "an_instance_that_asks_for_its_link_is_set_up_only_with_it"
  # Test: src-tauri/src/services/setup_link/tests.rs "a_link_expires_after_seven_days"
  # Test: src/pages/Setup.server.test.tsx "asks for the setup link when the instance asks for one and it was opened without one"
  @FR-SRV-10 @server
  Scenario Outline: A site that asks for its setup link takes no other
    Given an instance that asks for its setup link
    When someone sends the setup form with <link>
    Then no account is created and the answer says how to get a link

    Examples:
      | link                             |
      | no link                          |
      | a wrong link                     |
      | a link older than 7 days         |
      | a link that a newer one replaced |

  # Source: src-tauri/src/services/setup_link.rs
  # Test: src-tauri/tests/it/server_binary.rs "the_setup_link_creates_the_account_and_the_password_signs_in"
  # Test: src/pages/Setup.server.test.tsx "takes the token out of the address bar and sends it with the account"
  @FR-SRV-10 @server
  Scenario: The setup link creates the account, once
    Given a running instance without an account
    When the operator asks for a setup link
    Then the site asks for the link at once
    When the trader opens it and fills in the form
    Then the account is created and the password signs in
    And the same link is refused afterwards

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-account-step.sh "a rerun with --setup-link makes the link before the instance starts, and prints it"
  # Test: server/ci/smoke-native.sh "The setup link was not made before the instance's first start."
  # Test: server/ci/smoke-native.sh "The setup link's token is in the journal."
  @FR-SRV-11 @server
  Scenario: The site never shows an open form when a link was asked for
    Given an install with --setup-link
    When the installer runs
    Then the link is made before the instance first starts
    And it is printed at the end
    And it is in no install log, nginx log or journal

  # Source: server/install/lib/common.sh
  # Test: server/ci/smoke-native.sh "The scripted install did not create the account."
  # Test: server/ci/smoke-native.sh "The password is in the journal."
  # Test: src-tauri/src/headless/account/tests.rs "a_scripted_setup_creates_the_account_once"
  @FR-SRV-12 @server
  Scenario: A script installs OpenAlgo with its account
    Given a script that hands the account's password over on standard input
    When the installer has run
    Then the trader can sign in with that password
    And the password is in no log, process list or journal
    When the script runs again with another password
    Then the account is left as it was

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-account-step.sh "a scripted account that fails takes the instance offline and the install stops"
  # Test: server/ci/test-account-step.sh "an instance taken offline is not started (openalgo-ctl, update.sh)"
  # Test: server/ci/test-account-step.sh "a rerun that makes the link brings it back online"
  @FR-SRV-13 @server
  Scenario: An account that could not be made keeps the site off
    Given an install that asked for a setup link or a scripted account
    When it cannot be made
    Then the instance is stopped and switched off, and the installer says why
    And neither openalgo-ctl nor update.sh starts it
    When the installer runs again and it can be made
    Then the instance starts

  # Source: src-tauri/src/headless/account.rs
  # Test: src-tauri/src/headless/account/tests.rs "setup_creates_the_account_without_two_factor_by_default"
  # Test: src-tauri/src/headless/account/tests.rs "setup_refuses_when_an_account_exists"
  @FR-SRV-14 @server
  Scenario: The account is created over SSH
    Given a stopped instance without an account
    When the operator runs setup and answers its questions
    Then the account exists with two-factor sign-in off
    When they run setup for another account
    Then it is refused

  # Source: src-tauri/src/headless/account.rs
  # Test: src-tauri/src/headless/account/tests.rs "reset_needs_the_typed_confirmation"
  # Test: src-tauri/src/headless/account/tests.rs "reset_starts_fresh_with_the_new_password"
  @FR-SRV-14 @server
  Scenario: A forgotten password on a server
    Given a stopped instance whose password was forgotten
    When the operator runs reset without typing RESET
    Then nothing changes
    When they type RESET and choose a new password
    Then the account keeps its name and only the new password signs in
    And the broker keys are gone and the API key is new

  # Source: src-tauri/src/headless/two_factor.rs
  # Test: src-tauri/src/headless/two_factor/tests.rs "off_needs_the_password_only"
  # Test: src-tauri/src/headless/two_factor/tests.rs "on_enrolls_a_new_authenticator_after_the_password"
  @FR-SRV-15 @server
  Scenario: The phone with the authenticator is lost
    Given an account with two-factor sign-in on
    When the operator runs "two-factor off" and gives the account's password
    Then the password alone signs in
    When they run "two-factor on"
    Then a new authenticator is shown
    And it counts only after a right code from it

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-os-release.sh "expect ubuntu 26.10 1"
  # Test: server/ci/test-os-release.sh "expect debian 11 2"
  @FR-SRV-16 @server
  Scenario Outline: Which systems the native install takes
    Given a server that runs <system>
    When the operator runs install.sh
    Then it <answer>

    Examples:
      | system       | answer                               |
      | Ubuntu 22.04 | installs                             |
      | Debian 13    | installs                             |
      | Ubuntu 26.10 | installs, with a note                |
      | Debian 14    | installs, with a note                |
      | Ubuntu 20.04 | refuses and names the Docker install |
      | Debian 11    | refuses and names the Docker install |

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-installers.sh "port 80 in use, nothing changed"
  # Test: server/ci/test-installers.sh "install-multi.sh: a bad --email changes nothing"
  @FR-SRV-17 @server
  Scenario: Another web server holds port 80
    Given a server where Apache listens on port 80
    When the operator runs an installer
    Then it names Apache and stops
    And nothing on the server has changed

  # Source: server/install/lib/common.sh
  # Test: server/ci/smoke-native.sh "install.sh refuses a package without the release workflow's signature"
  # Test: server/ci/smoke-native.sh "update.sh refuses an unsigned package"
  # Test: .github/workflows/server.yml "The signature check fails closed"
  @FR-SRV-18 @server
  Scenario Outline: An unsigned download is refused
    Given <download> that OpenAlgo's release workflow did not sign
    When the operator runs <script> with it
    Then it is refused with the reason and nothing is installed

    Examples:
      | download   | script            |
      | a package  | install.sh        |
      | a package  | update.sh         |
      | an image   | install-docker.sh |

  # Source: server/install/install.sh
  # Test: server/ci/smoke-native.sh "install.sh, second run: nothing changes"
  # Test: .github/workflows/server.yml "A second run changes nothing"
  @FR-SRV-19 @server
  Scenario: An installer run twice
    Given a server that is set up
    When the operator runs the same installer again
    Then it says "Nothing changed"
    And the site, the ports, the domain and the proxy's secret are as before

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-installers.sh "a first Docker install stopped by its certificate"
  # Test: server/ci/test-installers.sh "the same command again carries on, with this version's files"
  # Test: server/ci/test-installers.sh "an address that was not set is set by the next run, once"
  @FR-SRV-19 @server
  Scenario: An install cut short carries on
    Given a domain that does not point at the server yet
    When the operator runs install-docker.sh
    Then it stops at the certificate and OpenAlgo is not started
    When the domain is right and they run the same command again
    Then OpenAlgo is started

  # Source: server/install/install-multi.sh
  # Test: server/ci/test-installers.sh "install-multi.sh: two sites, one address for Let's Encrypt"
  # Test: .github/workflows/server.yml "A run of the downloaded script alone, for a second domain"
  @FR-SRV-20 @server
  Scenario: Two traders on one server
    Given one trader's instance on ports 5000 and 8765
    When the operator adds a second trader with their own domain
    Then the second instance runs on ports 5001 and 8766
    And each trader opens only their own domain

  # Source: server/systemd/openalgo@.service
  # Test: server/ci/smoke-native.sh "One instance cannot see another's data or credential"
  @FR-SRV-20 @server
  Scenario: One trader's instance cannot read another's data
    Given two native instances on one server
    When one of them looks at the data folders and secrets
    Then it finds only its own

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-host-rules.sh "the firewall's rules"
  # Test: server/ci/smoke-native.sh "The app listens on"
  # Test: server/ci/check-host.sh "The firewall opens HTTP and HTTPS before the certificate"
  @FR-SRV-21 @server
  Scenario: Only SSH and the site are reachable
    Given a server whose SSH was moved to port 2222
    When the installer has run
    Then the firewall lets in SSH on its port, HTTP and HTTPS
    And ports 5000 and 8765 answer on the server itself only

  # Source: server/nginx/openalgo-default.conf
  # Test: server/ci/web-checks.sh "Names and addresses other than the domain get no answer from nginx"
  # Test: src-tauri/src/server/host/tests.rs "the_server_build_answers_only_its_domain_and_loopback"
  # Test: src-tauri/src/server/tests/proxy.rs "a_name_other_than_the_domain_gets_400_and_spends_nothing"
  @FR-SRV-22 @server
  Scenario: A scanner that tries the IP address finds nothing
    Given OpenAlgo on algo.example.com
    When a request comes for the server's IP address or for another name
    Then nginx closes it without an answer
    And the app itself would refuse it too

  # Source: server/nginx/openalgo.conf.template
  # Test: server/ci/web-checks.sh "Every security header once, on a page, an API answer and an error."
  # Test: src-tauri/src/server/tests/proxy.rs "https_from_the_trusted_proxy_alone_marks_cookies_secure"
  @FR-SRV-23 @server
  Scenario Outline: Every answer carries the security headers once
    Given OpenAlgo on its own domain
    When a browser gets <answer> over HTTPS
    Then each security header is there exactly once

    Examples:
      | answer                             |
      | a page                             |
      | an API answer                      |
      | an error                           |
      | a refusal nginx makes on its own   |

  # Source: server/nginx/openalgo.conf.template
  # Test: server/ci/web-checks.sh "The feed checks Origin, through nginx"
  @FR-SRV-24 @server
  Scenario: The feed works at the site's address
    Given OpenAlgo on algo.example.com
    When an SDK program connects to wss://algo.example.com/ws
    Then it is connected
    And a page of another site is refused there

  # Source: src-tauri/src/server/source.rs
  # Test: src-tauri/src/server/tests/proxy.rs "a_request_without_the_proxys_secret_is_not_proxied"
  # Test: src-tauri/src/server/source/tests.rs "the_trusted_proxy_names_the_visitor"
  # Test: src-tauri/src/server/source/tests.rs "a_forged_header_from_any_other_peer_changes_nothing"
  @FR-SRV-25 @server
  Scenario: Only the real nginx names a visitor
    Given an instance behind its nginx
    When nginx passes a request on with the instance's secret
    Then limits and bans count the visitor's own address
    When a request arrives without that secret
    Then what it says about its sender is ignored

  # Source: server/install/lib/common.sh
  # Test: server/ci/smoke-native.sh "The proxy's secret: root only, sent by nginx, a credential of the unit"
  # Test: server/ci/smoke-docker.sh "the app refuses to start without the proxy's secret"
  # Test: src-tauri/src/server/source/tests.rs "a_proxy_secret_is_long_visible_and_never_shown"
  @FR-SRV-26 @server
  Scenario: The proxy's secret stays with root
    Given an installed instance
    Then its secret file is readable by root only
    And the secret is not on the app's command line or in its environment
    And in Docker the app does not start without it

  # Source: server/nginx/openalgo-http.conf
  # Test: server/ci/check-host.sh "at once all reached the app"
  @FR-SRV-27 @server
  Scenario Outline: A burst of alerts reaches the app
    Given OpenAlgo behind nginx
    When 60 <kind> alerts arrive at once from one address
    Then nginx passes every one on to the app

    Examples:
      | kind     |
      | strategy |
      | Chartink |
      | Flow     |

  # Source: server/nginx/openalgo.conf.template
  # Test: none
  @FR-SRV-28 @server @no-automated-test
  Scenario: nginx's log gives no key away
    Given an SDK call with the API key in its query and an alert at a webhook address
    When both have passed through nginx
    Then the log shows the call without its query
    And the alert is not in the log

  # Source: server/install/lib/common.sh
  # Test: server/ci/check-host.sh "Automatic security updates"
  # Test: server/ci/check-host.sh "needrestart never restarts openalgo@"
  @FR-SRV-29 @server
  Scenario: Security updates do not stop trading
    Given an installed server
    When the daily security updates are installed
    Then they come from the security archive only
    And the server does not reboot
    And OpenAlgo is not restarted

  # Source: server/install/lib/common.sh
  # Test: server/ci/check-host.sh "SSH settings untouched"
  # Test: server/ci/check-host.sh "the journal has a size cap"
  @FR-SRV-30 @server
  Scenario: An unattended install leaves SSH alone
    Given an install that takes every default
    When it has run
    Then the kernel's network settings are tightened and the journal has a size limit
    And no SSH setting has changed

  # Source: server/install/lib/common.sh
  # Test: server/ci/check-host.sh "a wrong sign-in (401) is counted"
  # Test: server/ci/check-host.sh "a refused cross-site sign-in (403) is not counted"
  # Test: server/ci/test-host-rules.sh "Cloudflare without real_ip"
  @FR-SRV-31 @server
  Scenario: fail2ban bans the guesser, not the trader
    Given a trader who said yes to fail2ban for OpenAlgo's sign-in
    When a visitor sends a wrong password
    Then it counts towards a ban
    When a page of another site makes the trader's browser send a sign-in
    Then it does not count
    And behind Cloudflare, where nginx does not see the visitor, the sign-in is not watched

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-host-rules.sh "the sign-in jail spares Cloudflare"
  # Test: server/ci/test-host-rules.sh "the SSH jail does not"
  # Test: server/ci/test-cloudflare.sh "the sign-in jail spares Cloudflare, and is reloaded once"
  # Test: server/ci/test-cloudflare.sh "a network Cloudflare gave up can be banned again"
  # Test: server/ci/test-cloudflare.sh "no answer from Cloudflare leaves the list in the jail"
  # Test: server/ci/test-cloudflare.sh "cloudflare on for the first time, without an answer: a newer list in the jail stays"
  # Test: server/ci/test-host-rules.sh "without an answer, the list the jail has"
  # Test: server/ci/test-cloudflare.sh "a Cloudflare address banned before is let in again, and no other"
  @FR-SRV-31 @server
  Scenario: A domain moves behind Cloudflare after fail2ban was turned on
    Given fail2ban watches OpenAlgo's sign-in
    When the operator puts the domain behind Cloudflare without "openalgo-ctl cloudflare on"
    And a visitor sends wrong passwords
    Then none of Cloudflare's addresses is banned, so the other visitors still get in
    And update.sh keeps the list of Cloudflare's addresses up to date
    And it lifts a ban on one of them that an earlier version set
    But a guesser who does not come through Cloudflare is banned as before
    And one who does is held by OpenAlgo's own sign-in limits only, on any site

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-installers.sh "update.sh and change-domain.sh keep to 00:30 to 08:00 IST"
  @FR-SRV-32 @server
  Scenario Outline: An update or a domain change at the wrong time
    Given it is <time> IST
    When the operator runs update.sh or change-domain.sh
    Then it <answer>

    Examples:
      | time  | answer                             |
      | 00:29 | is refused and nothing has changed |
      | 00:30 | may run                            |
      | 08:00 | is refused and nothing has changed |
      | 10:15 | is refused and nothing has changed |
      | 23:55 | is refused and nothing has changed |

  # Source: server/install/update.sh
  # Test: server/ci/smoke-native.sh "update.sh to a build that does not start: rolled back"
  @FR-SRV-33 @server
  Scenario: An update that does not start is rolled back
    Given a running instance
    When update.sh installs a version that does not start
    Then the old version is put back with the data from before the update
    And the instance answers again and the update's copy is gone

  # Source: server/install/update.sh
  # Test: server/ci/test-installers.sh "update.sh whose backup fails keeps no copy and starts both instances"
  @FR-SRV-33 @server
  Scenario: An update without room for its copy
    Given two running instances and a full disk
    When update.sh cannot copy the second one's data
    Then nothing is updated
    And both instances run again and no copy is left

  # Source: server/install/update.sh
  # Test: server/ci/test-update.sh "a Docker host's openalgo-ctl, shared file and nginx files follow its instances"
  # Test: server/ci/test-update.sh "files left at the earlier version come with the next run, at the same version"
  # Test: server/ci/test-update.sh "a native update brings nginx's shared settings from the new package"
  @FR-SRV-44 @server
  Scenario: The server's own files follow an update
    Given a Docker host whose instance and openalgo-ctl are of 1.0.14
    When update.sh has moved the instance to 1.0.15
    Then openalgo-ctl, the shared file and the nginx files are 1.0.15's, from the signed package

  # Source: server/install/update.sh
  # Test: server/ci/test-update.sh "the new version does not answer"
  # Test: server/ci/test-update.sh "the release's package is not signed"
  # Test: server/ci/test-update.sh "a full disk: the earlier openalgo-ctl and files are put back, the next run finishes"
  # Test: server/ci/test-update.sh "nginx refuses the new shared settings: the earlier ones are put back"
  @FR-SRV-44 @server
  Scenario Outline: The server's own files stay when they cannot follow
    Given a Docker host whose instance and openalgo-ctl are of 1.0.14
    When update.sh is run and <event>
    Then the files of 1.0.14 are in place and the run says what happened

    Examples:
      | event                                     |
      | the new version does not answer           |
      | the release's package is not signed       |
      | one of the files cannot be written        |

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-update.sh "old images go; those in use, stopped, to go back to or not ours stay"
  # Test: server/ci/test-update.sh "no image goes when an instance's image cannot be told"
  @FR-SRV-44 @server
  Scenario: Old images do not fill the disk
    Given a Docker host with the images of several earlier releases
    When an update has succeeded
    Then each instance's image and the one it ran before are kept
    And the other releases' images are gone, unless a container uses them

  # Source: server/nginx/openalgo.conf.template
  # Test: server/ci/check-cloudflare.sh "on, from Cloudflare's address"
  # Test: server/ci/check-cloudflare.sh "on, from any other address"
  @FR-SRV-46 @server
  Scenario Outline: Whose address counts behind Cloudflare's proxy
    Given an instance with Cloudflare <state>
    When a request from <address> names another address as the visitor
    Then OpenAlgo counts <counted>

    Examples:
      | state | address                   | counted                   |
      | off   | one of Cloudflare's       | Cloudflare's address      |
      | on    | one of Cloudflare's       | the visitor it names      |
      | on    | any other address         | the address it comes from |

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-cloudflare.sh "a web page: not taken as Cloudflare's list"
  # Test: server/ci/test-cloudflare.sh "every address: not taken as Cloudflare's list"
  # Test: server/ci/test-cloudflare.sh "update.sh brings Cloudflare's networks up to date"
  @FR-SRV-46 @server
  Scenario: Cloudflare's list of addresses is read again
    Given an instance with Cloudflare on
    When update.sh reads the list and the answer is Cloudflare's
    Then nginx believes the addresses in it and no others
    And an answer that is not such a list, or none, leaves the one in place

  # Source: server/install/lib/common.sh
  # Test: server/ci/test-cloudflare.sh "on is refused while the domain is DNS only"
  # Test: server/ci/test-cloudflare.sh "openalgo-ctl status says that on is not safe once the domain is DNS only"
  # Test: server/ci/test-cloudflare.sh "update.sh says that on is not safe once the domain is DNS only"
  @FR-SRV-46 @server
  Scenario: Cloudflare without its proxy is not safe
    Given a domain whose record is DNS only
    When the operator turns Cloudflare on
    Then it is refused, and nothing changes
    But where it was on before, "openalgo-ctl status" and "update.sh" say it is not safe and how to turn it off

  # Source: server/install/openalgo-ctl
  # Test: server/ci/test-cloudflare.sh "off again leaves nothing behind"
  # Test: server/ci/test-cloudflare.sh "off is refused without an answer while the domain goes through Cloudflare"
  @FR-SRV-46 @server
  Scenario: Cloudflare is turned off
    Given an instance with Cloudflare on
    When the operator turns it off
    Then nginx counts the address each request comes from
    But while the domain still goes through Cloudflare it asks first

  # Source: server/install/install.sh
  # Test: server/ci/test-release-files.sh "install.sh alone uses the latest release's shared file"
  # Test: server/ci/test-release-files.sh "a release this script does not work with runs its own copy"
  @FR-SRV-45 @server
  Scenario: An installer downloaded while master is ahead of the release
    Given install.sh downloaded on its own from master, and 1.0.15 the latest release
    When it is run
    Then its shared file is 1.0.15's
    And if 1.0.15 needs its own install.sh, that copy runs with the same arguments

  # Source: server/install/install.sh
  # Test: server/ci/test-release-files.sh "a release without a server installer: it stops and says so"
  # Test: server/ci/test-release-files.sh "GitHub cannot be reached: it stops and says so"
  @FR-SRV-45 @server
  Scenario: The release's files cannot be had
    Given install.sh downloaded on its own
    When the release it is about has no such file, or GitHub cannot be reached
    Then it stops, says so, and nothing on the server has changed

  # Source: server/install/update.sh
  # Test: server/ci/smoke-native.sh "update.sh to an older version: refused, nothing stopped"
  @FR-SRV-34 @server
  Scenario: An update to an older version
    Given a running instance
    When the operator gives update.sh an older version
    Then it is refused
    And the instance was not stopped and no copy was made

  # Source: server/install/change-domain.sh
  # Test: server/ci/test-change-domain.sh "a move, with the certificate before anything is stopped"
  # Test: server/ci/smoke-native.sh "change-domain.sh: to a new domain and back"
  @FR-SRV-35 @FR-SRV-36 @server
  Scenario: An instance moves to a new domain
    Given an instance on algo.example.com
    When the operator moves it to new.example.com
    Then the instance serves the new domain and runs again
    And the old nginx site is kept beside the new one

  # Source: server/install/change-domain.sh
  # Test: server/ci/test-change-domain.sh "the certificate is refused"
  # Test: server/ci/test-change-domain.sh "the server address is refused"
  # Test: server/ci/test-change-domain.sh "nginx refuses the new site"
  # Test: server/ci/test-change-domain.sh "OpenAlgo does not answer"
  # Test: server/ci/test-change-domain.sh "the session is lost while OpenAlgo starts"
  # Test: server/ci/smoke-native.sh "change-domain.sh: a move that fails puts the old domain back"
  @FR-SRV-35 @FR-SRV-36 @server
  Scenario Outline: A move that fails leaves the old domain working
    Given a running instance on algo.example.com
    When the move to new.example.com stops because <event>
    Then the instance runs and serves algo.example.com as before
    And the same command run again finishes the move

    Examples:
      | event                                   |
      | the new domain gets no certificate      |
      | the app's address cannot be written     |
      | nginx refuses the new site              |
      | OpenAlgo does not answer after the start |
      | the SSH session is lost                 |

  # Source: server/install/change-domain.sh
  # Test: server/ci/test-change-domain.sh "a half-moved server: the same command finishes"
  # Test: server/ci/test-change-domain.sh "a half-moved server goes back to its old domain"
  # Test: server/ci/test-change-domain.sh "a copy of an old site is never written over"
  @FR-SRV-35 @server
  Scenario: A move that was cut short is finished or undone
    Given a server where nginx is on new.example.com and the app still on algo.example.com
    When the operator runs change-domain.sh again
    Then new.example.com works, and the copy of the old site is unchanged
    When the operator asks for algo.example.com instead
    Then algo.example.com works again

  # Source: server/install/change-domain.sh
  # Test: server/ci/test-change-domain.sh "the certificate is refused"
  @FR-SRV-35 @server
  Scenario: The new domain gets no certificate
    Given an instance on algo.example.com
    When Let's Encrypt refuses a certificate for new.example.com
    Then the instance keeps serving algo.example.com and was not stopped

  # Source: server/install/openalgo-ctl
  # Test: server/ci/test-installers.sh "openalgo-ctl setup: started again after Ctrl+C"
  # Test: server/ci/test-installers.sh "started again after a lost session"
  # Test: server/ci/test-installers.sh "openalgo-ctl backup that fails starts the instance again and keeps no half copy"
  @FR-SRV-36 @server
  Scenario Outline: A command that breaks off leaves the instance running
    Given a running instance that openalgo-ctl stopped for a command
    When <event>
    Then the instance is started again

    Examples:
      | event                               |
      | the operator presses Ctrl+C         |
      | the SSH session is lost             |
      | the disk is full during a backup    |

  # Source: server/install/openalgo-ctl
  # Test: server/ci/test-installers.sh "openalgo-ctl stops at a name it does not know"
  @FR-SRV-36 @server
  Scenario: An instance name with a typing error
    Given an instance called main
    When the operator runs an openalgo-ctl command for "mian"
    Then it says that there is no such instance
    And nothing was stopped

  # Source: server/install/lib/common.sh
  # Test: server/ci/smoke-native.sh "openalgo-ctl backup keeps the newest 5"
  # Test: server/ci/test-installers.sh "openalgo-ctl backup that fails starts the instance again and keeps no half copy"
  @FR-SRV-37 @server
  Scenario: Backups are kept to the newest five
    Given six older backups of an instance
    When the operator makes another
    Then the newest five are kept, the new one among them
    And a backup that fails leaves no half copy

  # Source: server/install/openalgo-ctl
  # Test: none
  @FR-SRV-37 @server @no-automated-test
  Scenario: A reset removes the backups
    Given an instance with backups and a forgotten password
    When openalgo-ctl reset succeeds
    Then no backup of that instance is left

  # Source: server/packaging/debian/prerm
  # Test: server/ci/smoke-native.sh "apt remove keeps the data"
  @FR-SRV-38 @server
  Scenario: Removing the package keeps the data
    Given a native instance
    When the operator removes the openalgo-server package
    Then the instance is stopped
    And its data folder is still there

  # Source: Dockerfile
  # Test: server/ci/check-image.sh "The image has a shell (above)."
  # Test: server/ci/check-image.sh "The image has setuid or setgid files (above)."
  # Test: server/ci/check-image.sh "The build history sets something named like a secret (above)."
  @FR-SRV-39 @server
  Scenario: The image holds the app and little else
    Given the OpenAlgo server image
    When its files, settings and history are read
    Then there is no shell, package manager or setuid file
    And it runs as user 1000
    And nothing in it names a secret

  # Source: docker-compose.yaml
  # Test: server/ci/check-container.sh "Dropped capabilities"
  # Test: server/ci/check-container.sh "A port is published on"
  # Test: server/ci/check-container.sh "The Docker socket is mounted."
  @FR-SRV-40 @server
  Scenario: The container is confined
    Given a container started from the reference compose file
    Then its root is read-only and it has no capabilities
    And its memory, processors, processes and logs are limited
    And its ports are published on the server itself only
    And only its data and the proxy's secret are mounted

  # Source: docker-compose.yaml
  # Test: server/ci/smoke-docker.sh "down and up keep the data"
  @FR-SRV-40 @server
  Scenario: A removed container keeps its data
    Given a Docker instance with its domain set
    When its container is removed and started again
    Then the domain is still set

  # Source: .github/workflows/server.yml
  # Test: .github/workflows/server.yml "Sign every digest (cosign, keyless)"
  # Test: .github/workflows/server.yml "The signature verifies, the SBOM and provenance are attached"
  # Test: .github/workflows/server-image-latest.yml "Verify the version's image and tag it latest and X.Y"
  @FR-SRV-41 @server
  Scenario: The published image is signed
    Given an image that passed every check on the main branch
    When it is published
    Then its signature is made and verified for x64 and ARM64
    And its list of parts and its build record are attached
    And "latest" and "1.0" move to it only when its release is published

  # Source: src-tauri/src/server/routes/settings.rs
  # Test: src-tauri/src/server/tests/proxy.rs "the_server_build_refuses_what_only_the_desktop_offers"
  # Test: src/pages/settings/ServerSettings.test.tsx "shows the OpenAlgo server addresses read-only, set by the installer, with no LAN switch"
  @FR-SRV-42 @server
  Scenario: Server Settings on a server is read-only
    Given a signed-in trader on a server
    When they open Server Settings
    Then the addresses are shown as set by the installer
    And there is no switch for other devices and no tunnel
    When a page sends a change all the same
    Then it is refused

  # Source: src/components/auth/StartFreshCard.tsx
  # Test: none
  @FR-SRV-43 @server @no-automated-test
  Scenario: The page for a forgotten password names the command
    Given an OpenAlgo server
    When a visitor opens "Forgot password?" on the sign-in page
    Then the page shows no form for a new password
    And it says to run "sudo openalgo-ctl reset" over SSH

  # Source: src/components/auth/ResetAccountCard.tsx
  # Test: src/components/auth/ResetAccountCard.test.tsx "is left out on a server, which has no desktop window to send the trader to"
  @FR-SRV-43 @server
  Scenario: No page on a server offers to remove the account
    Given an OpenAlgo server
    When a visitor opens the page for a forgotten password
    Then the desktop's Reset Account is not on it
