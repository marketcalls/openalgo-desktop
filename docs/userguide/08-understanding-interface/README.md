# 08 - Understanding the Interface

## Introduction

This chapter is the map of OpenAlgo Desktop: the side menu, the bar over the
page, the account menu, the strip at the bottom, and what each page is for.
The other chapters use the names given here.

OpenAlgo Desktop 1.0.15 has a new look, the same as OpenAlgo web's. The pages
moved from the bar at the top into a **side menu** at the left. If you used an
older version, see [Where things moved](#where-things-moved).

The same pages also open in a browser on the same computer at
`http://127.0.0.1:5000` while the app runs, and in a browser on your phone if
you [allow other devices](../../user/troubleshooting.md#another-device-a-firewall-or-a-tunnel).

## The parts of the window

```
+------------+-----------------------------------------------------------+
| OpenAlgo < | Page title        [broker] [LIVE] (mode) (light/dark) (O) |
|            +-----------------------------------------------------------+
| HOME       |                                                           |
|  Dashboard |                                                           |
| BOOKS      |                                                           |
|  Positions |                      the page                             |
|  Orderbook |                                                           |
|  ...       |                                                           |
| TERMINALS  |                                                           |
|  Charts    |                                                           |
|  ...       |                                                           |
|            +-----------------------------------------------------------+
|            | broker | 1 session      www.openalgo.in  ...    v1.0.15  |
+------------+-----------------------------------------------------------+
```

| Part | Where | What it holds |
| --- | --- | --- |
| Side menu | At the left | Every page, in groups |
| Top bar | Over the page | The page's title, the mode badge and switch, light or dark, and your initial |
| Account menu | Your initial, at the top right | **Profile**, **API Key**, **Connected devices**, **Check for Updates** and **Logout** |
| Status strip | Along the bottom | The broker, the number of signed-in sessions, links and the app's version |

On a phone there is no side menu and no status strip. See
[On a phone](#on-a-phone).

## The side menu

The guides write a page's place as its group and its name: **Books**,
**Orderbook** means the **Orderbook** entry under the **Books** heading. The
app draws the group headings in capitals.

| Group | Entry | Opens |
| --- | --- | --- |
| **Home** | **Dashboard** | Funds, master contract status and shortcuts ([chapter 07](../07-dashboard-overview/README.md)) |
| **Books** | **Positions** | Open positions, with close buttons ([chapter 14](../14-positions-holdings/README.md)) |
| | **Orderbook** | Today's orders, with modify and cancel, and a **GTT** tab |
| | **Tradebook** | Today's fills |
| | **Holdings** | Your delivery holdings (not shown for a crypto broker) |
| | **PnL Tracker** | The day's profit and loss as a curve ([chapter 24](../24-pnl-tracker/README.md)) |
| | **Action Center** | Orders waiting for your approval in Semi-Auto mode ([chapter 22](../22-action-center/README.md)) |
| **Terminals** | **Charts** | The charting terminal ([chapter 32](../32-charting-terminal/README.md)) |
| | **Scalping** | The keyboard-driven scalping terminal ([guide](../../scalping.md)) |
| | **Agent** | Ask about your account and the market in a chat, on a model you set up under **Admin**, **Agent Config** |
| **Tools** | **Tools** | Options and analysis tools: option chain, Greeks, OI tracker, max pain, straddles, strategy builder and more ([chapter 31](../31-tools/README.md)). The number beside it is how many there are |
| **Automate** | **Strategies** | Multi-leg strategies with risk management, and their webhooks |
| | **Flow Editor** | Drag-and-drop workflows ([chapter 21](../21-flow-visual-builder/README.md)) |
| | **Platforms** | Setup pages for TradingView, GoCharting and Chartink |
| | **Alerts** | Where order alerts go: Telegram, WhatsApp, Slack and Discord ([chapter 23](../23-telegram-bot/README.md)) |
| **Data** | **Historify** | Download and keep historical data |
| | **Search** | Find any instrument's OpenAlgo symbol |
| | **Master Contract** | The symbol list per exchange, **Force Download**, **Reload Cache** |
| **System** | **Logs** | Live Logs, Sandbox Logs, Latency Monitor, Traffic Monitor, Security Logs, Health Monitor |
| | **Sandbox** | Analyzer mode settings: capital, leverage, square-off times, charges and P&L |
| | **API Key** | Your API key, Auto or Semi-Auto order mode, the Playground, and tokens for AI clients ([chapter 09](../09-api-key-management/README.md)) |
| | **Connected devices** | Phones and TVs signed in to your OpenAlgo with a code ([guide](../../user/device-sign-in.md)) |
| | **Leverage** | Leverage settings (shown only for a crypto broker) |
| | **Server Settings** | Ports, addresses, and access from other devices |
| | **Admin** | Freeze quantities, market holidays and timings, Diagnostics, Agent Config, Remote MCP, Device sign-in, and the security, traffic and latency dashboards |
| | **Profile** | Your account, the broker and server configuration, toasts and sounds, theme and navigation, two-factor sign-in |
| | **Docs** | [docs.openalgo.in](https://docs.openalgo.in) in your browser |

The page you are on is marked. A page inside another one marks its parent:
**Live Logs** marks **Logs**, and the option chain marks **Tools**.

There is no Python Strategies entry: the Python Strategy Host is not in this
version.

### Open or narrow

In a window at least 1280 pixels wide the side menu is open, with names. In a
narrower window it shows only icons; rest the pointer on an icon to read its
name. The button beside the OpenAlgo name at the top of the menu narrows it.
To open it again, choose the logo in the same place; a touch screen shows an
icon there instead. OpenAlgo remembers your choice.

### Scroll bars

A scroll bar shows while you scroll and hides again after a moment. Moving the
mouse to its place at the edge shows it too, so you can drag it.

### If you prefer the old bar

Open **System**, **Profile**, the **Theme** tab. Under **Navigation**, choose
**Top bar** instead of **Side rail**. The pages Dashboard, Orderbook,
Tradebook, Positions, Charts, Platforms, Strategies, Logs and Tools are then
tabs along the top; in a narrower window the last ones move under **More**.
Everything else is in the account menu, under the side menu's headings. The
guides describe the side menu.

## The top bar

At the left is the title of the page you are on. A page inside another one
shows both, such as **Logs / Live Trading Logs**. At the right:

| Control | What it does |
| --- | --- |
| Upward arrow | A newer version is out. Choose it to read about it and update. Not shown otherwise |
| Broker badge | The broker logged in now (hidden in a narrow window) |
| **Live** / **Analyze** badge | Where orders go now. In a wide window it reads **Live Mode** or **Analyze Mode** |
| Mode switch | The button after the badge. Switches between Live and Analyze for everything: the app, the API, webhooks and AI clients |
| Light or dark | Switches the theme. Only in Live mode: analyzer mode has its own look |
| Your initial | Opens the account menu |

Rest the pointer on a button to read what it does: the mode switch says
**Switch to Analyze mode** or **Switch to Live mode**.

### How to tell the mode at a glance

In Live mode the badge is a solid plate. In analyzer mode the whole window
changes: it turns to a dark petrol blue with cyan, the lines between the parts
are dashed, and the badge reads **Analyze**. Read the badge before you place
an order.

Switching shows "Switched to Analyze mode" or "Switched to Live mode", and on
the way into analyzer mode a reminder that it is for testing. See
[chapter 15](../15-analyzer-mode/README.md).

## The account menu

Choose your initial at the top right. Beside the side menu, and on a phone, the
menu holds what belongs to your account: **Profile**, **API Key**, **Connected
devices** and the two entries below. The side menu, and **Menu** on a phone,
list every other page.

With the **Top bar**, in the charting terminal and in the Flow editor nothing
else on the screen leads to those pages, so the menu lists them too, under the
side menu's headings: **PnL Tracker**, **Holdings** and **Action Center** under
**Books**, **Scalping** and **Agent** under **Terminals**, **Flow Editor** and
**Alerts** under **Automate**, **Historify**, **Search** and **Master
Contract** under **Data**, and **Sandbox**, **Leverage**, **Server Settings**,
**Admin** and **Docs** under **System**. Where a guide says "Open **Books**,
**Holdings**", look there. Historify and the Playground list the same pages in
one column.

Two entries are only in this menu:

| Entry | What it does |
| --- | --- |
| **Check for Updates** | Asks for a newer version ([guide](../../user/updating.md)) |
| **Logout** | Signs you out, after a confirmation |

### Logging out

**Logout** asks first, because automated orders and running strategies stop
and open positions are no longer managed. After you log out, the API,
webhooks, the market data feed and AI clients are off until you sign in again,
and the broker session ends.

## Pages that fill the window

The charting terminal (**Charts**), the Playground, **Historify** and the
Flow editor use the whole window. They have no side menu and no status strip.
Their own bar holds the mode badge, the switches and your initial, and a
**Dashboard** button that leads back.

On **Historify** the mode badge is a button too: choosing it switches the
mode, the same as the switch beside it.

**Agent** and Historify's charts keep the side menu but start with it narrow,
to leave more room.

## On a phone

A phone shows the same pages in another arrangement:

- **Along the bottom**: Dashboard, Orderbook, Positions, Charts and **Menu**.
- **Menu** (or the menu button at the top left) lists every page in the same
  groups as the side menu. Where a guide says **Books**, **Tradebook**, tap
  **Menu**, then **Tradebook** under **Books**.
- **The mode switch** and light or dark are not in the bar at the top. They
  are the first two rows of **Menu**: **Switch to Analyze mode** (or **Switch
  to Live mode**) and **Switch to dark mode** (or light). The badge in the bar
  still shows the mode.
- **Your initial** at the top right opens the account menu, with **Check for
  Updates** and **Logout**.
- The charting terminal has no **Menu**. Its own bar keeps the mode switch,
  and an arrow at the left leads back to the dashboard.
- Tables become lists of cards, with the same buttons.

A narrow browser window on a computer shows the phone arrangement too. The
app's own window never gets that narrow.

## Where things moved

| Before 1.0.15 | From 1.0.15 |
| --- | --- |
| Dashboard, Orderbook, Tradebook, Positions, Trading, Platforms, Strategies, Logs and Tools in the bar at the top | The side menu (or choose **Top bar** in **Profile**, **Theme**) |
| Holdings, Action Center, PnL Tracker in the profile menu | Side menu, **Books** |
| Scalping, Agent in the profile menu | Side menu, **Terminals** |
| Flow Editor, Alerts in the profile menu | Side menu, **Automate** |
| Historify, Search, Master Contract in the profile menu | Side menu, **Data** |
| Sandbox, Server Settings, Admin, Leverage in the profile menu | Side menu, **System** |
| Profile, API Key, Connected devices in the profile menu | Side menu, **System**, and the account menu |
| **Check for Updates**, **Logout** in the profile menu | The account menu (your initial, at the top right) |
| Version and sessions in the footer | The status strip at the bottom |
| Violet in analyzer mode | Dark petrol and cyan, with dashed lines |

In 1.0.16 the charting page changed its name from **Trading** to **Charts**,
and the account menu stopped repeating the pages of the side menu.

## What each page is for

### Books

- **Orderbook**: today's orders, with counts of buy, sell, completed, open and
  rejected orders. **Filters**, **Refresh**, **Export** to CSV, modify or
  cancel an open order, or **Cancel All**. The **GTT** tab lists GTT triggers.
- **Tradebook**: every fill today, with symbol, side, quantity, price and
  time. **Export** to CSV.
- **Positions**: open and closed positions of the day with LTP, P&L and P&L %,
  a **Live** badge while prices stream, **Settings** for grouping and filters,
  **Refresh**, **Export**, a close button on each row and **Close All**. See
  [chapter 14](../14-positions-holdings/README.md).
- **Holdings**: delivery holdings with value, investment and P&L, and **Add**
  and **Exit** buttons that open an order ticket.

If a refresh fails, the rows you had stay on the page with a note that says
when they were read.

### API Key and the Playground

**System**, **API Key** shows your API key (masked; the eye button reveals
it), **Copy** and **Regenerate**, the **Order Execution Mode** (Auto or
Semi-Auto), the **AI clients (MCP)** card, and **Open Playground**. See
[chapter 09](../09-api-key-management/README.md).

The Playground is a request tester for the API, with your API key filled in:
choose an endpoint from the list at the left, edit the JSON body, choose
**Send**, and read the response. It also has a WebSocket tester for the market
data feed. See [chapter 10](../10-placing-first-order/README.md).

### Search

**Data**, **Search**: type part of a name to find its OpenAlgo symbol, the
broker's symbol, exchange, token, lot size and freeze quantity.

### Platforms

**Automate**, **Platforms**: setup pages for TradingView, GoCharting and
Chartink. Each shows the webhook address and builds the alert message for you.
See [chapter 16](../16-tradingview-integration/README.md).

### Logs

**System**, **Logs** opens a page of cards:

| Card | What it shows |
| --- | --- |
| **Live Logs** | Live orders and API requests with their answers |
| **Sandbox Logs** | Every request made while analyzer mode was on |
| **Latency Monitor** | Order and API round-trip times |
| **Traffic Monitor** | Requests, status codes and durations |
| **Security Logs** | Banned addresses and the thresholds that ban them |
| **Health Monitor** | Feed and system health, orders whose outcome is not known yet, alerts |

## Pages outside the menus

| Page | Where you meet it |
| --- | --- |
| Select Broker (`/broker`) | After sign-in when no broker is logged in |
| Broker Configuration (`/broker/config`) | From Select Broker, or **System**, **Profile**, **Broker** tab |
| Port page | At start, when port 5000 is held by another program |
| Update window | From the upward arrow in the top bar, or **Check for Updates** |

Until a broker is logged in, every page leads to Select Broker except
**Profile**, **Server Settings** and **Connected devices**.

## Common elements

| Element | Meaning |
| --- | --- |
| Toasts (small messages at a corner) | Order placed, filled, rejected; errors. Position, count and duration are set in **System**, **Profile**, **Alerts** tab |
| Green / red figures | Profit / loss |
| `--` in place of a figure | OpenAlgo does not have that figure. It is not zero |
| **Live** / **Paused** badge on Positions and Holdings | Prices are streaming / streaming is paused while the page is hidden |

---

**Previous**: [07 - Dashboard overview](../07-dashboard-overview/README.md)

**Next**: [09 - API key management](../09-api-key-management/README.md)
