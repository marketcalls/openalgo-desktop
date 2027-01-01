Feature: Messages on Telegram, WhatsApp, Slack and Discord
  The trader hears what their orders did where they want to hear it, and can
  ask the bots for their account. Nobody else can.

  # Source: src-tauri/src/messaging/channels/categories.rs
  # Test: src-tauri/src/messaging/channels/categories.rs "each_alerting_topic_has_its_group"
  # Test: src-tauri/src/messaging/channels/categories.rs "the_same_topics_raise_an_alert_as_before"
  @FR-MSG-01
  Scenario Outline: What raises an alert
    When <event>
    Then an alert goes to the channels that receive "<group>"

    Examples:
      | event                              | group                           |
      | an order is placed                 | Orders placed                   |
      | a smart order has nothing to do    | Orders placed                   |
      | an order is modified               | Orders modified                 |
      | an order is cancelled              | Orders cancelled                |
      | every open order is cancelled      | Orders cancelled                |
      | a position is closed               | Positions closed                |
      | a basket order is done             | Basket, split and options orders |
      | an options order is done           | Basket, split and options orders |
      | a GTT order is triggered           | GTT orders                      |

  # Source: src-tauri/src/messaging/channels/subscriber.rs
  # Test: src-tauri/src/messaging/channels/subscriber/tests.rs "only_the_groups_routed_to_a_channel_reach_it"
  # Test: src/pages/alerts/AlertsIndex.test.tsx "routes one group to one channel from the grid"
  @FR-MSG-01
  Scenario: A channel receives the groups the trader ticked
    Given Slack receives "GTT orders" only
    When an order is placed and a GTT order is triggered
    Then Slack gets one message, about the GTT order

  # Source: src-tauri/src/messaging/channels/categories.rs
  # Test: src-tauri/src/messaging/channels/categories.rs "failures_and_engine_events_raise_no_alert"
  # Test: src-tauri/src/messaging/channels/subscriber/tests.rs "an_order_event_reaches_each_channel_once_and_a_failure_none"
  @FR-MSG-02
  Scenario Outline: What raises no alert
    Given every channel receives every group
    When <event>
    Then no channel gets a message

    Examples:
      | event                                    |
      | an order is refused                      |
      | an order's outcome is not confirmed      |
      | a change to an order fails               |
      | an order fills in the sandbox            |

  # Source: src-tauri/src/messaging/channels/settings.rs
  # Test: src-tauri/src/messaging/channels/settings/tests.rs "with_nothing_saved_the_bots_receive_every_order_and_webhooks_nothing"
  # Test: src-tauri/src/messaging/channels/settings/tests.rs "slack_cannot_be_switched_on_without_a_webhook"
  @FR-MSG-03
  Scenario: A new installation
    Given the trader has never opened the Alerts page
    Then Telegram and WhatsApp receive every group of orders once their bots run
    And no channel receives "Needs you"
    And Slack and Discord are off
    And they cannot be switched on before a webhook is saved

  # Source: src-tauri/src/messaging/channels/formatting.rs
  # Test: src-tauri/src/messaging/channels/formatting/tests.rs "the_mode_banner_follows_the_mode"
  # Test: src-tauri/tests/it/messaging.rs "telegram_alerts_follow_bus_events_while_the_bot_is_started"
  @FR-MSG-04
  Scenario Outline: Real or not is the first thing an alert says
    Given the trader is in <mode>
    When an order is placed
    Then the alert says "<banner>"

    Examples:
      | mode          | banner                       |
      | live mode     | LIVE MODE - Real Order       |
      | analyzer mode | ANALYZE MODE - No Real Order |

  # Source: src-tauri/src/messaging/alerts.rs
  # Test: src-tauri/src/messaging/alerts.rs "an_alert_reads_ist_whatever_the_computer_zone"
  @FR-MSG-04
  Scenario: The time of an alert is Indian time
    Given a computer that is set to UTC
    When an order is placed at 09:15:07 IST
    Then the alert says 09:15:07

  # Source: src-tauri/src/messaging/channels/subscriber.rs
  # Test: src-tauri/src/messaging/channels/subscriber/tests.rs "a_failing_channel_does_not_stop_the_others"
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "a_stalled_provider_does_not_hold_up_the_other"
  @FR-MSG-05
  Scenario Outline: One channel in trouble
    Given Slack and Discord both receive order alerts
    And <trouble>
    When an order is placed
    Then Discord gets its message

    Examples:
      | trouble                              |
      | the saved Slack webhook is damaged   |
      | Slack does not answer                |

  # Source: src-tauri/src/messaging/channels/notice.rs
  # Test: src-tauri/src/messaging/channels/subscriber/tests.rs "a_whatsapp_logout_reaches_every_channel_that_is_on_whatever_its_groups"
  # Test: src-tauri/src/messaging/whatsapp/mod.rs "a_logout_is_told_once_until_paired_again_or_unlinked"
  # Test: src-tauri/src/messaging/channels/notice.rs "a_logout_waits_in_the_inbox_until_it_is_over"
  @FR-MSG-06
  Scenario: WhatsApp logs the app out
    Given WhatsApp alerts and Slack are on, and Slack receives no order group
    When WhatsApp logs the linked device out
    Then Slack gets one message that says so and where to pair again
    And a channel that is switched off gets nothing
    And the Agent's Inbox shows it until the device is paired again or unlinked

  # Source: src-tauri/src/messaging/telegram/bot.rs
  # Test: src-tauri/src/messaging/telegram/bot.rs "every_command_and_button_passes_the_gate"
  # Test: src-tauri/tests/it/messaging.rs "telegram_mode_buttons_need_the_linked_user_in_a_private_chat"
  @FR-MSG-07
  Scenario Outline: Who the Telegram bot answers
    When <sender> sends <command>
    Then <answer>

    Examples:
      | sender                        | command  | answer                              |
      | a user who is not linked      | /funds   | the bot asks them to link first     |
      | a user who is not linked      | /help    | the bot answers with its commands   |
      | the linked user, in a group   | /funds   | the bot says nothing                |
      | the linked user, in private   | /funds   | the bot answers with the funds      |

  # Source: src-tauri/src/messaging/telegram/bot.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_polls_answers_commands_links_and_stops_cleanly"
  # Test: src-tauri/tests/it/messaging.rs "telegram_link_never_calls_the_given_host_even_without_a_broker"
  # Test: src-tauri/tests/it/messaging.rs "telegram_link_guesses_are_throttled_per_sender"
  @FR-MSG-08
  Scenario Outline: Linking a Telegram account
    When a user sends "/link" with <what>
    Then <result>
    And no address given with it is called

    Examples:
      | what                                           | result                              |
      | the trader's API key                           | the account is linked               |
      | a wrong key                                    | the link is refused                 |
      | the right key after ten wrong ones in a minute | they are told to try later          |

  # Source: src-tauri/src/messaging/telegram/bot.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_mode_answers_only_a_link_with_the_current_api_key"
  @FR-MSG-09
  Scenario: A new API key ends the old link
    Given a linked Telegram user
    When the trader makes a new API key
    Then "/mode" no longer tells that user the trading mode
    And the bot asks them to link again

  # Source: src-tauri/src/messaging/telegram/bot/closeall.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_closeall_asks_first_and_closes_once_when_confirmed"
  # Test: src-tauri/tests/it/messaging.rs "telegram_closeall_follows_the_mode_and_the_key_and_tells_a_failure"
  @FR-MSG-10
  Scenario: Closing everything from the phone
    Given a linked Telegram user with open positions
    When they send "/closeall"
    Then the bot asks "Are you sure?" with a button to confirm and one to cancel
    And nothing is closed before they confirm
    And a second tap on the same question closes nothing again
    And the bot answers that the question was already answered

  # Source: src-tauri/src/messaging/telegram/reconnect.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_keeps_trying_while_telegram_cannot_be_reached"
  # Test: src-tauri/tests/it/messaging.rs "telegram_comes_back_after_server_errors_and_failing_polls"
  # Test: src/pages/telegram/TelegramIndex.test.tsx "shows the next attempt and reads the status until the bot is running"
  @FR-MSG-11
  Scenario: Telegram cannot be reached
    Given the trader starts the bot while Telegram is out of reach
    Then the page shows when the bot tries again
    And the bot keeps trying until Telegram answers or the trader stops it

  # Source: src-tauri/src/messaging/telegram/reconnect.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_flood_control_is_waited_out_and_start_says_how_long"
  @FR-MSG-11
  Scenario: Telegram asks the bot to wait
    Given Telegram told the bot to wait 300 seconds
    When the trader starts the bot again
    Then nothing is sent to Telegram before the wait is over
    And the page says how long is left

  # Source: src-tauri/src/messaging/telegram/reconnect.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_a_refused_token_ends_the_attempts"
  # Test: src/pages/telegram/TelegramIndex.test.tsx "says why when Telegram refused the token"
  @FR-MSG-12
  Scenario: Telegram refuses the token
    Given a bot token that Telegram does not know
    When the trader starts the bot
    Then the bot does not run and does not try again
    And the page says that the token was refused

  # Source: src-tauri/src/messaging/telegram/mod.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_resumes_at_sign_in_without_waiting_and_stops_during_a_wait"
  @FR-MSG-13
  Scenario Outline: The bot after a sign-in
    Given the trader left the bot <left>
    When they sign in
    Then the bot is <state>

    Examples:
      | left    | state         |
      | started | started again |
      | stopped | not started   |

  # Source: src-tauri/src/messaging/telegram/pacing.rs
  # Test: src-tauri/tests/it/messaging.rs "telegram_alerts_keep_to_the_rate_limit_and_arrive_in_order"
  @FR-MSG-14
  Scenario: More alerts than the rate limit allows
    Given a Telegram rate limit of 2 messages a minute
    When three orders are placed at once
    Then two alerts arrive at once and the third within the next minute
    And they arrive in the order of the orders

  # Source: src-tauri/src/messaging/whatsapp/mod.rs
  # Test: src-tauri/tests/it/messaging.rs "whatsapp_unpaired_refuses_sends_and_starts"
  # Test: src-tauri/src/messaging/whatsapp/mod.rs "pairing_state_machine_and_events"
  @FR-MSG-15
  Scenario: WhatsApp before it is paired
    Given WhatsApp was never paired
    When the trader sends a test message or starts the bot
    Then it is refused and they are told to pair the device first

  # Source: src-tauri/src/messaging/whatsapp/mod.rs
  # Test: src-tauri/tests/it/messaging.rs "whatsapp_pairing_times_out_without_reaching_whatsapp"
  @FR-MSG-15
  Scenario: A pairing that is not finished
    Given the trader started a pairing and did not scan the code
    When the time for it is over
    Then the page says that the pairing timed out
    And WhatsApp is not paired

  # Source: src-tauri/src/messaging/whatsapp/mod.rs
  # Test: src-tauri/src/messaging/whatsapp/mod.rs "every_command_passes_the_owner_gate"
  @FR-MSG-16
  Scenario Outline: Who the WhatsApp bot answers
    Given WhatsApp is paired with the trader's number
    When <sender> sends "/funds"
    Then <answer>

    Examples:
      | sender                                        | answer                             |
      | the trader, in the chat with themselves       | the bot answers with the funds     |
      | the trader, in a chat with somebody else      | the bot says nothing               |
      | somebody else                                 | the bot says it is for the owner   |
      | anybody, in a group                           | the bot says nothing               |

  # Source: src-tauri/src/messaging/whatsapp/mod.rs
  # Test: src-tauri/tests/it/messaging.rs "whatsapp_notify_validation_and_attachments_refused"
  @FR-MSG-17
  Scenario: A file from the computer is not sent
    When a program with the API key asks to send a file from the computer by WhatsApp
    Then it is refused with status 400

  # Source: src-tauri/src/messaging/channels/webhook/mod.rs
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "slack_refuses_anything_else"
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "discord_refuses_anything_else"
  @FR-MSG-18
  Scenario Outline: An address that is not the channel's
    When the trader saves <address> as the Slack webhook
    Then it is refused and the message shows what a Slack webhook looks like

    Examples:
      | address                                             |
      | http://hooks.slack.com/services/T1/B2/xyz           |
      | https://hooks.slack.com.example.net/services/T1/B2  |
      | https://127.0.0.1/services/T1/B2/xyz                |
      | a Discord webhook                                   |

  # Source: src-tauri/src/messaging/channels/webhook/mod.rs
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "a_provider_name_resolving_to_a_private_address_is_never_posted_to"
  @FR-MSG-18
  Scenario: A name that leads into the trader's network
    Given the name of Discord's server leads to 192.168.1.10
    When an alert is to be posted to Discord
    Then nothing is sent and the reason speaks of a private network

  # Source: src-tauri/src/messaging/channels/webhook/mod.rs
  # Test: src-tauri/src/messaging/channels/notify/tests.rs "a_slack_message_shows_mentions_as_text"
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "nothing_posted_to_discord_can_mention_anyone"
  @FR-MSG-19
  Scenario Outline: A message cannot call everybody
    When a message with "<mention>" is posted to <channel>
    Then the mention is shown as text and nobody is notified by it

    Examples:
      | channel | mention    |
      | Slack   | <!channel> |
      | Discord | @everyone  |

  # Source: src-tauri/src/messaging/channels/webhook/send.rs
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "a_queued_post_is_never_sent_to_a_webhook_removed_meanwhile"
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "a_queued_post_is_never_sent_once_the_channel_is_switched_off"
  @FR-MSG-20
  Scenario Outline: A waiting message is not sent after all
    Given a message to Slack is waiting to be sent
    When the trader <change>
    Then the message is not sent

    Examples:
      | change                    |
      | removes the Slack webhook |
      | switches Slack off        |

  # Source: src-tauri/src/messaging/sealed.rs
  # Test: src-tauri/src/messaging/telegram/db.rs "config_token_is_sealed_and_unchanged_writes_are_skipped"
  # Test: src-tauri/src/messaging/whatsapp/db.rs "session_blob_is_sealed_and_conditional"
  # Test: src-tauri/src/messaging/channels/store/tests.rs "a_saved_webhook_is_sealed_and_reads_back"
  @FR-MSG-21
  Scenario Outline: Credentials of the channels are encrypted
    When the trader has saved <credential>
    Then the database does not contain it in readable form

    Examples:
      | credential                 |
      | a Telegram bot token       |
      | a WhatsApp pairing         |
      | a Slack webhook            |

  # Source: src-tauri/src/messaging/channels/page.rs
  # Test: src-tauri/src/server/tests/alert_channels.rs "a_saved_webhook_is_never_sent_back"
  # Test: src-tauri/src/messaging/channels/webhook/tests.rs "the_url_never_reaches_a_log_line_or_a_reply"
  # Test: src-tauri/tests/it/api_v1_telegram.rs "settings_are_saved_and_the_token_is_never_shown_whole"
  @FR-MSG-21
  Scenario: Saved credentials are not shown again
    Given a saved Slack webhook and a saved Telegram token
    When the trader opens the Alerts page and the Telegram settings
    Then the page says that a webhook is saved and does not show it
    And of the Telegram token only the beginning is shown
    And a failed post writes a log line without the webhook

  # Source: src-tauri/src/services/core.rs
  # Test: src-tauri/src/services/core.rs "requests_never_carry_the_key"
  @FR-MSG-22
  Scenario: The API key is not part of an alert
    Given a program places an order with the trader's API key
    When the alert for it is made
    Then the order it is made from has no API key

  # Source: src-tauri/src/messaging/channels/notify.rs
  # Test: src-tauri/src/messaging/channels/notify/tests.rs "a_message_needs_the_channel_switched_on"
  # Test: src-tauri/src/server/tests/alert_channels.rs "notify_needs_a_valid_key_from_the_body_or_the_header"
  # Test: src-tauri/src/messaging/channels/notify/tests.rs "a_long_message_is_refused_unless_shortening_is_asked_for"
  @FR-MSG-23
  Scenario Outline: A program sends a message to Slack
    When a program calls /api/v1/slack/notify <how>
    Then the answer has status <status>

    Examples:
      | how                                      | status |
      | with the API key while Slack is on       | 200    |
      | with a wrong API key                     | 401    |
      | with the API key while Slack is off      | 409    |
      | with a message of more than 4,000 characters | 400 |

  # Source: src/lib/trading/alertDelivery.ts
  # Test: src/lib/trading/alertDelivery.test.ts "makes a sound and shows a notification, and sends nothing outward"
  # Test: src/lib/trading/alertDelivery.test.ts "still sends to WhatsApp when Telegram refused"
  @FR-MSG-24
  Scenario: A price alert on a chart
    Given a price alert that the trader set without choosing a channel
    When the price is reached
    Then there is a sound and a notification
    And no message is sent
    But an alert set to Telegram and WhatsApp is sent to both, also when one refuses

  # Source: src-tauri/src/messaging/mod.rs
  # Test: src-tauri/src/messaging/mod.rs "a_stranger_gets_one_reply_an_hour"
  # Test: src-tauri/tests/it/messaging.rs "telegram_replies_are_capped_and_groups_get_none"
  # Test: src-tauri/src/messaging/whatsapp/mod.rs "replies_are_capped_per_sender_and_never_go_to_groups"
  @FR-MSG-25
  Scenario Outline: A flood of messages to a bot
    When <sender> sends 500 commands within a minute
    Then the bot answers <times> times

    Examples:
      | sender        | times |
      | a stranger    | 1     |
      | a linked user | 20    |
