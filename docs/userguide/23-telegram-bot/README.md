# 23 - Telegram Bot (and WhatsApp, Slack, Discord)

## Introduction

OpenAlgo Desktop has a Telegram bot and a WhatsApp bot built in. Both send you
an alert when an order is placed, modified or cancelled, and both answer
commands such as `/positions` and `/pnl` from your phone. It can also post the
same alerts to a Slack or Discord channel (see [Slack and Discord](#slack-and-discord)),
and your Agent's bots can answer you in all four
(see [Talking to the Agent's bots](#talking-to-the-agents-bots)).

Every channel is on one page: **Automate**, **Alerts** in the side menu. Each
channel has an on/off switch, a **Send test** button, and the order events it
receives: orders placed, orders modified, orders cancelled, positions closed,
basket, split and options orders, and GTT orders. Telegram and WhatsApp are on for
every event until you change them; Slack and Discord are off until you save
their webhook. The page links to each channel's own page.

In the desktop, both bots are native: they run inside OpenAlgo Desktop and
need no Python. The Telegram bot answers the same commands as OpenAlgo web's,
less `/stoppython` (the desktop has no Python Strategy Host).

Both bots run only while OpenAlgo Desktop is open and you are signed in. A bot
you switched on starts again by itself when you sign in, and stops when you log
out or quit. If Telegram cannot be reached then (no internet yet, a firewall),
the Telegram bot keeps trying on its own until it gets through.

## Telegram

### Step 1: Create your bot

1. In Telegram, open **@BotFather** and send `/newbot`.
2. Give it a name and a username ending in `bot`.
3. Copy the token BotFather gives you. Treat it like a password.

### Step 2: Give the token to OpenAlgo

1. Open **Automate**, **Alerts**, choose **Open Telegram settings** (or **Set up
   Telegram**), then **Configuration**.
2. Paste the token in **Bot Token** and choose **Save Configuration**. Once
   saved, the page shows "Token is configured" and the field becomes **Update
   Token (optional)**; leave it blank to keep the saved token.
3. Back on the Telegram Bot page, choose **Start Bot**. The status card shows
   your bot's `@username` and "Bot is running". If Telegram has not answered
   yet, the card says **Reconnecting** with the time of the next attempt: the
   bot keeps trying by itself, and **Start Bot** tries again at once.

### Step 3: Link your Telegram account

1. Open your bot in Telegram and send `/start`.
2. Link it with your OpenAlgo API key (from **System**, **API Key**):

   ```
   /link <APIKEY> http://127.0.0.1:5000
   ```

   The bot checks the key and answers "Account linked successfully!".

In the desktop, the address after the key is stored for display only:
commands always run on this OpenAlgo Desktop, and the bot says so when you
link. Send the `/link` message in a private chat with the bot, then delete it
from the chat, since it contains your API key. Wrong keys are throttled per
Telegram account.

### What the bot answers

The bot answers only in a **private chat** with it, and only to linked users
(before linking it answers `/start`, `/help` and `/link`). Messages in a group
are ignored, so nobody in a group can use your buttons.

| Command | What it does |
| --- | --- |
| `/start` | Welcome message, or "Welcome back" when linked |
| `/help` | The list of commands |
| `/link <api_key> <host_url>` | Link your OpenAlgo account |
| `/unlink` | Remove the link and your stored data |
| `/status` | Connection status of the linked account |
| `/menu` | Buttons for the commands below |
| `/orderbook` | Open orders |
| `/tradebook` | Executed trades |
| `/positions` | Current positions |
| `/holdings` | Holdings |
| `/funds` | Available, collateral and utilized funds |
| `/pnl` | Realized and unrealized P&L |
| `/quote <symbol> [exchange]` | A quote, for example `/quote RELIANCE` or `/quote NIFTY NSE_INDEX` |
| `/chart <symbol> [exchange] [type] [interval] [days]` | A chart image. `type` is `intraday`, `daily` or `both` (default both); interval `1m`, `5m`, `15m`, `30m`, `1h` or `D`; for example `/chart RELIANCE NSE intraday 15m 10` |
| `/closeall` | Close all open positions, after a **Yes, close all** confirmation |
| `/mode` | Shows whether trading is live or analyze, with a button to switch |

Notes:

- Every answer follows analyzer mode: with it on, the books, funds and
  `/closeall` are the sandbox's.
- `/closeall` closes positions only (it does not cancel open orders). With
  **Semi-Auto** selected on the API Key page it is refused, like any API
  client's close (see [22 - Action Center](../22-action-center/README.md)).
- `/mode` changes the mode for the whole app, exactly like the mode switch at
  the top right of the app.

### Order alerts

While the bot is running, the linked user gets a message for each order
placed, smart order, basket, split, options and multi-leg order, modify,
cancel, cancel all, position close, and GTT placed, modified, cancelled,
triggered or expired. Sandbox orders are marked **ANALYZE MODE - No Real
Order**. Failed and invalid requests are not alerted, as on the web. Alerts
are not sent while the bot is stopped, nor for the events you switched off for
Telegram in **Automate**, **Alerts**.

### The Telegram Bot pages

- **Telegram Bot**: status, **Start Bot** or **Stop Bot**, total and active
  users, **Test Message** (**Send Test**, while the bot runs), the most used
  commands of the last 7 days, and **Broadcast Message** (**Send Broadcast**
  sends a message to every linked user, after a confirmation).
- **Configuration**: the token, **Broadcast Messages** (allow or block
  broadcasts) and **Rate Limit (messages per minute)**. The rate limit caps
  what OpenAlgo sends each linked user: order alerts, notifications sent
  through the API, broadcasts and messages from these pages. A message above
  it waits for its turn, so a burst of order alerts arrives late but complete
  and in order; a message that could not go within the next minute (a burst
  of API notifications, for example) is not sent. OpenAlgo web stores this
  setting without applying it. Replies to bot commands have fixed limits of
  their own: 20 a minute to a linked user, 60 a minute in all, and one an
  hour to someone who has not linked.
- **Users**: each Telegram user with the OpenAlgo account, notification state
  and last activity; **Send Message** to one user, or **Unlink** them.
- **Analytics**: users and commands over the last 7 and 30 days.

### Chart alerts on Telegram

An alert on a chart (**Terminals**, **Charts**) can also message you on
Telegram: tick
**Telegram** under **When it fires** on the alert form. The bot must be
running and your account linked. See
[32 - Charting Terminal](../32-charting-terminal/README.md).

## WhatsApp

### Pairing

1. Open **Automate**, **Alerts**, then choose **Set up WhatsApp**.
2. Choose **Start pairing**. A QR code appears (it refreshes about every 30
   seconds), with a **pair code** below it.
3. On your phone open WhatsApp, **Linked devices**, **Link a device**, and scan
   the QR code, or use the pair code instead.
4. The status changes to **Connected** and "Device paired (owner: your
   OpenAlgo user name)". The bot starts by itself.

OpenAlgo Desktop becomes one of your WhatsApp linked devices, like WhatsApp
Web. The page never shows your phone number.

#### Keep the number's SIM in the phone (India, from 1 January 2027)

From 1 January 2027 a rule of India's Department of Telecommunications binds
messaging apps to the SIM, as the Press Information Bureau release of
12 December 2026 on the DoT's SIM-binding directions announced: the phone the
WhatsApp account runs on must hold the SIM of that account's number. OpenAlgo
Desktop is a linked device of that account, so:

- Keep the paired number's SIM in the phone WhatsApp runs on. A dual-SIM
  phone may ask which SIM the account belongs to.
- If WhatsApp logs that phone's account out, its linked devices are dropped
  with it, OpenAlgo Desktop included.
- WhatsApp may also log a linked device out on its own. It has not published
  when it does.

Either way, pair the device again on the WhatsApp page. OpenAlgo tells you
on your other alert channels when this happens (see
[Disconnecting](#disconnecting)).

### Alerts and commands

- **Order alerts** go to your own number: they arrive in your chat with
  yourself. They cover the same order events as the Telegram alerts.
- **Commands**: send them from your own WhatsApp, outside groups. Only the
  paired owner is answered.

| Command | What it does |
| --- | --- |
| `/start`, `/help`, `/menu` | The list of commands |
| `/status` | Whether the bot is connected and the device paired |
| `/orderbook`, `/tradebook`, `/positions`, `/holdings`, `/funds`, `/pnl` | The same books as on Telegram, as text |
| `/quote <symbol> [exchange]` | A quote (exchange defaults to NSE) |
| `/closeall` | Closes all positions (no confirmation step) |
| `/mode` | Shows whether trading is live or analyze (it does not switch) |

- **Send a one-off message**: once paired, the page can send a WhatsApp
  message to any number (digits with the country code, for example
  `919876543210`).
- **Chart alerts**: tick **WhatsApp** under **When it fires** on a chart
  alert.

### The session is kept encrypted

OpenAlgo keeps the WhatsApp session as one encrypted snapshot in its
database, locked with the same key your OpenAlgo password unlocks; nothing
of it is written to disk in the clear. It is saved after pairing, every few
minutes when it changes, and when the bot stops, so a restart does not need a
new pairing. It travels with a backup of your data folder.

### Disconnecting

**Disconnect** removes the paired device after you confirm; pair again to
receive alerts. If WhatsApp itself logs the device out, the page and every
send say "WhatsApp logged this device out, so alerts cannot be sent. Pair it
again from the /whatsapp page in OpenAlgo."

OpenAlgo also tells you unasked, once per logout: a "WhatsApp Logged Out"
message on every other alert channel that is switched on in **Automate**,
**Alerts** (Telegram while its bot runs and your account is linked with
notifications on, Slack, Discord), with the address of the WhatsApp page.
This message is not one of the event groups and cannot be unticked, because
nobody would choose not to hear that their alerts stopped; a channel switched
off stays silent, and WhatsApp itself is never asked to carry it. Pairing the
device again, or disconnecting it, means the next logout is told again.

## When a scalping stop needs you

If a scalping stop was hit and its position is not closed (the broker refused the
exit, did not answer, or left the order unfilled), OpenAlgo sends "Stop Needs You"
on your alert channels, so you hear of it with the browser closed, and "Stop No
Longer Needs You" when it is over. A Close you pressed that ends this way is told too.
Every channel that is switched on in **Automate**, **Alerts** and has at least one
group ticked gets it. The message says what happened and what to do
([Scalping](../../scalping.md#how-you-are-told)).

## Slack and Discord

OpenAlgo can post your order alerts to a Slack or Discord channel through an
**incoming webhook**: an address the channel gives you, which lets anyone who
holds it post into that channel. There is no bot to run.

1. Create the webhook. In Slack: an app with **Incoming Webhooks** switched on,
   then **Add New Webhook to Workspace** and the channel; the address starts
   with `https://hooks.slack.com/services/`. In Discord: the channel's
   **Edit Channel**, **Integrations**, **Webhooks**, **New Webhook**, **Copy
   Webhook URL**; the address starts with `https://discord.com/api/webhooks/`.
2. In OpenAlgo open **Automate**, **Alerts**, then **Set up Slack** or **Set up
   Discord**. Paste the address in **Webhook URL** and choose **Save webhook**.
   Saving switches the channel on.
3. Choose **Send test** to check that the message arrives.

The address is treated like a password: OpenAlgo accepts only Slack's or
Discord's own webhook addresses, keeps it encrypted with the keys your
password unlocks, never shows it again (to change it, save a new one), and
never writes it to a log. **Remove webhook** deletes it from OpenAlgo; delete it
in Slack or Discord too if it leaked. A post goes only to Slack's or Discord's servers on
the internet, never to your own computer or home network. Nothing in an alert
can mention a whole channel: Slack's `<!channel>` and Discord's `@everyone`
are shown as text.

Alerts are sent in the background and never hold up an order. If Slack or
Discord stops answering, up to 100 alerts wait for it, and more are dropped;
a failed alert is not sent again later, because by then the market has moved.
Anyone who can read the channel sees your alerts.

Programs can post their own messages too, with your API key, at
`/api/v1/slack/notify` and `/api/v1/discord/notify` (30 a minute each), as on
OpenAlgo web. A Flow workflow can post with the **Slack** and **Discord**
nodes ([chapter 21](../21-flow-visual-builder/README.md)), and a chart alert
can go to Slack or Discord like Telegram.

## Talking to the Agent's bots

If you use the AI Agent, you can talk to its bots from these apps too: ask from
your phone what you would ask in OpenAlgo, and read the answer there. The chat is
also in OpenAlgo, with its charts. Everything is switched on by you, one app at a
time, in **Agent**, **Settings**, **Chat apps**, and it works only while OpenAlgo
is open and you are signed in.

| App | How to set it up |
| --- | --- |
| Telegram | Start the Telegram bot, choose **Pair**, **Make a code**, and send `/pair` and the code to the bot in a private chat |
| WhatsApp | Link your phone on the WhatsApp page, then choose **Turn on WhatsApp**. Your bots answer in your chat with yourself and in no other chat |
| Slack | Make your own Slack app from the manifest the page gives you, save its two tokens, then pair with a code in a direct message to it |
| Discord | Make your own Discord application, save its bot token, then pair with a code in a direct message to it |

A code works once, for ten minutes, and for one account. Never send it in a
group or a channel: one that others could read stops working.

**Who is answered.** Only the account you paired, in its own chat with the bot.
Nobody else gets an answer. What you forward or quote is not read as yours.

**Commands.** Telegram and WhatsApp take `/new`, `/stop`, `/bots` and `/usage`;
in Slack and Discord write the word alone, or use the app's slash commands.

**Orders.** A bot cannot trade from an app until you turn on **Trade from
Telegram** (or the app's own switch) there. Each order is then shown in full, with
Live or Sandbox, and waits for your **Approve**; in WhatsApp you write `approve`
and the number in the message. An approval counts for that one order, once, and
for ten minutes. A smart order also says what you hold and the order that
follows from it, and is not sent when you hold something else by then. Cancelling
or closing everything, two orders at once and
anything that does not fit in the message can be denied there, and is approved
in OpenAlgo. Your limits and the Agent's stop switch hold as in the app. With
the switch off, the app only says that a request waits in OpenAlgo.

**Pictures.** An image, video or sound that one of the Agent's connectors made
for your answer comes after it as a file, up to four for an answer. A file over
50 MB (Discord: 10 MB) stays in the chat in OpenAlgo, and a line tells you so. A
table the bot drew comes as text. A chart is in OpenAlgo's chat only.

**A Discord channel.** You can also be answered in one channel of a server.
Everyone who can open it reads the answers, your positions and P&L included, so
pick one only you can open. No order is asked for or approved there.

**To stop it,** turn off **Answer in Telegram** to pause, or **Unpair**. A new
OpenAlgo password unpairs every app. If you lost your phone, unpair it in
OpenAlgo and end its sessions in the app itself.

What a bot answers goes through the servers of the app you ask from, like any
message there. OpenAlgo takes keys, passwords and your broker's account number
out first, but not your positions or figures. What was sent stays in that app,
also after you delete the chat in OpenAlgo.

## After a forgotten password or an account reset

Setting a new password from the sign-in page (Forgot password) cannot open
what the old password locked, which includes the Telegram token, the
WhatsApp session and the Slack and Discord webhooks, and it changes your API
key. Save your Telegram bot's token again, choose **Start Bot**, and send the
bot `/link` again with the new API key. Pair WhatsApp again and save the Slack
and Discord webhooks again. If you talked to the Agent's bots from an app,
connect Slack and Discord and pair each app again. **Reset account** unlinks all
of them.

## Troubleshooting

| What you see | Cause and fix |
| --- | --- |
| **Start Bot** is greyed out | No token saved. Save it on Configuration. |
| The bot does not answer | OpenAlgo is closed or you are not signed in; the bot is stopped; or you wrote in a group. Write to the bot in a private chat. |
| The Telegram Bot page shows **Reconnecting** | This computer cannot reach Telegram yet. The bot keeps trying on its own, waiting longer each time up to five minutes, and **Start Bot** tries at once. Check the internet connection, a firewall or a VPN. |
| "Telegram asked the bot to wait" | Telegram's flood control. The bot tries again when the wait ends; **Start Bot** cannot shorten it and says how long is left. |
| "Telegram did not accept the bot token" | The token was revoked or mistyped. Copy it again from BotFather, save it on Configuration, then choose **Start Bot**. |
| "Failed to validate API key" on `/link` | Wrong key, or a key from OpenAlgo web. Copy it from this desktop's API Key page. |
| Too many link attempts | Wait, then try again with the right key. |
| No order alerts on Telegram | The bot is stopped, or your account is not linked (the Users page lists who is linked and whether notifications are on). |
| `/closeall` refused | Semi-Auto is on. Close positions in the app, or switch to Auto. |
| WhatsApp shows Not paired after it worked | WhatsApp logged the device out (removed under **Linked devices** on your phone, the phone's own account logged out, which from 1 January 2027 happens when the phone lacks the number's SIM, or WhatsApp refused its login), or the password was reset. Pair again. |
| A "WhatsApp Logged Out" message on Telegram, Slack or Discord | WhatsApp logged OpenAlgo's linked device out, so WhatsApp alerts stopped. Pair it again on the WhatsApp page. |
| "Pairing timed out" | Choose **Start pairing** again and scan within the time. |
| No alerts on Slack or Discord | The channel is switched off, or the event is not ticked for it, in **Automate**, **Alerts**; or no webhook is saved. |
| "no longer accepts this webhook" | The webhook was deleted in Slack or Discord, or its channel archived. Create a new one and save it. |

---

**Previous**: [22 - Action Center](../22-action-center/README.md)

**Next**: [24 - PnL Tracker](../24-pnl-tracker/README.md)
