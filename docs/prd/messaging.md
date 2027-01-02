# Messages: Telegram, WhatsApp, Slack and Discord

The app tells the trader what their orders did, on the channels they choose.
Telegram and WhatsApp can also be asked: a trader away from the screen reads
their positions or closes them from the phone. Slack and Discord only receive.

## Scope

- In: order alerts and their routing, the Telegram bot, the WhatsApp bot and
  its pairing, Slack and Discord webhooks, messages sent through the API,
  where a price alert goes when it fires.
- Out: how a price alert is set on a chart
  ([charting-terminal.md](charting-terminal.md)) or in a workflow
  ([flow.md](flow.md)).
- Both builds. The bots work while the app is open and the trader is signed in.

## Requirements

### Order alerts

- **FR-MSG-01** Orders placed, modified and cancelled, positions closed, basket, split and options orders, and GTT orders raise an alert; each of these six groups can be sent to any of the four channels. (`src-tauri/src/messaging/channels/categories.rs`) A seventh, "Needs you", is the Agent's (FR-AI-207).
- **FR-MSG-02** An order that failed, was refused or is unconfirmed raises no alert on any channel. (`src-tauri/src/messaging/channels/categories.rs`)
- **FR-MSG-03** Without any setting Telegram and WhatsApp receive every group of orders, and Slack and Discord receive nothing until a webhook is saved. (`src-tauri/src/messaging/channels/settings.rs`)
- **FR-MSG-04** An alert says whether the order was real or in analyzer mode, and gives its time in IST. (`src-tauri/src/messaging/channels/formatting.rs`)
- **FR-MSG-05** A channel that is slow or fails does not hold up the other channels. (`src-tauri/src/messaging/channels/subscriber.rs`)
- **FR-MSG-06** When WhatsApp logs the app out, every other channel that is switched on is told once, whatever groups it receives, and the Agent's Inbox shows it until the device is paired again or unlinked. (`src-tauri/src/messaging/channels/notice.rs`)

### Telegram bot

- **FR-MSG-07** The bot answers account commands only to a linked user in a private chat; in groups it says nothing. (`src-tauri/src/messaging/telegram/bot.rs`)
- **FR-MSG-08** A user is linked by sending the trader's API key; an address given with it is never called, and guesses are limited. (`src-tauri/src/messaging/telegram/bot.rs`)
- **FR-MSG-09** A link ends when the API key is replaced: the bot then answers with nothing but a request to link again. (`src-tauri/src/messaging/telegram/bot.rs`)
- **FR-MSG-10** Closing all positions from Telegram asks for a confirmation first, and each question is answered once; a later press is told so. (`src-tauri/src/messaging/telegram/bot/closeall.rs`)
- **FR-MSG-11** The bot keeps trying while Telegram cannot be reached, waits as long as Telegram asks for, and shows the next attempt on its page. (`src-tauri/src/messaging/telegram/reconnect.rs`)
- **FR-MSG-12** A token that Telegram refuses ends the attempts, and the page says why. (`src-tauri/src/messaging/telegram/reconnect.rs`)
- **FR-MSG-13** After a sign-in the bot runs again if the trader had left it on, and stays off if they had stopped it. (`src-tauri/src/messaging/telegram/mod.rs`)
- **FR-MSG-14** Telegram alerts above the trader's rate limit wait their turn and arrive complete and in order. (`src-tauri/src/messaging/telegram/pacing.rs`)

### WhatsApp

- **FR-MSG-15** WhatsApp is linked as a device of the trader's own number, by QR code or pair code; before that nothing can be sent. (`src-tauri/src/messaging/whatsapp/mod.rs`)
- **FR-MSG-16** The bot answers the owner only, and only in the chat with themselves. (`src-tauri/src/messaging/whatsapp/mod.rs`)
- **FR-MSG-17** A file on the trader's computer cannot be sent through the app, neither over the API nor from the page. (`src-tauri/src/messaging/whatsapp/mod.rs`)

### Slack and Discord

- **FR-MSG-18** Only an address that is a Slack or Discord webhook is accepted, and nothing is posted to a name that leads into the trader's own network. (`src-tauri/src/messaging/channels/webhook/mod.rs`)
- **FR-MSG-19** A message cannot call a whole channel: mentions arrive as plain text. (`src-tauri/src/messaging/channels/webhook/mod.rs`)
- **FR-MSG-20** Nothing is posted after the trader has switched a channel off or removed its webhook, also not what was already waiting. (`src-tauri/src/messaging/channels/webhook/send.rs`)

### What a message and a page never contain

- **FR-MSG-21** The Telegram token, the WhatsApp session and the Slack and Discord addresses are stored encrypted and are never shown in full, sent back or logged. (`src-tauri/src/messaging/sealed.rs`)
- **FR-MSG-22** An alert is made from the order without its API key. (`src-tauri/src/services/core.rs`)

### Other senders

- **FR-MSG-23** A program can send a message to a channel over `/api/v1` with the API key; it is refused when the channel is off. (`src-tauri/src/messaging/channels/notify.rs`)
- **FR-MSG-24** A price alert set on a chart makes a sound and a notification, and goes to Telegram, WhatsApp, Slack or Discord only when the trader chose that for this alert. (`src/lib/trading/alertDelivery.ts`)

### Replies

- **FR-MSG-25** A stranger who writes to a bot gets one reply an hour, and a linked user or the owner a fixed number a minute. (`src-tauri/src/messaging/mod.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Replies to a stranger | 1 an hour |
| Replies to a linked user or the owner | 20 a minute |
| Replies of a bot in all | 60 a minute |
| Attempts to link a Telegram account | 10 a minute and 30 an hour for a sender |
| Telegram alerts to one user | 30 a minute unless set, 1 to 120 |
| Telegram tries again after | 10 seconds, then longer, at most every 5 minutes |
| Telegram alerts waiting to be sent | at most 1,000 |
| Length of a Telegram or WhatsApp message | at most 4,096 characters |
| Length of a Slack message | at most 4,000 characters |
| Length of a Discord message | at most 2,000 characters |
| WhatsApp numbers in one call | at most 5 |
| `/closeall` on WhatsApp | closes at once; only Telegram asks first |
| Slack and Discord posts waiting | at most 100 for each |
| Messages through the API | 30 a minute; a Telegram broadcast 5 a minute |

## Different from OpenAlgo web

- The bots are built in; no Python service runs beside the app.
- The Telegram rate limit is applied. The web stores the setting and does not
  use it.
- A host sent with `/link` is not called, because there is only one app to
  link to: this one.
- `/stoppython` and its buttons do not exist, because the Python Strategy Host
  is not in the app.
- A second tap on "Yes, close all" does nothing. On the web it closes
  everything again, and at a broker whose position book lags that opens
  positions the other way.

## Related

- Scenarios: [messaging.feature](../bdd/messaging.feature)
- [Telegram chapter of the user guide](../userguide/23-telegram-bot/README.md)
- [webhooks.md](webhooks.md) for alerts that come in,
  [orders.md](orders.md), [rest-api.md](rest-api.md)
