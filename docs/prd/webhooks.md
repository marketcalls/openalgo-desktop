# Webhooks and the tunnel

A webhook is an address that another program calls to make the app trade:
TradingView, GoCharting, Chartink, or anything that can send a web request. It
is for traders whose signals come from outside. This page covers the ways in,
what protects them, and how a call from the internet reaches an app on the
trader's own computer.

## Scope

- In: alerts from TradingView and GoCharting, Chartink strategies, the
  strategy webhook, the Flow webhook, the built-in ngrok tunnel, the public
  address of a server. The address of an automation is one more way in, with
  the tunnel and the logs of this page; what it does is in
  [agent-and-mcp.md](agent-and-mcp.md) (FR-AI-255 to 257).
- Out: what a strategy does with an alert
  ([strategy-module-rms.md](strategy-module-rms.md)), what a workflow does
  with it ([flow.md](flow.md)), the REST API itself
  ([rest-api.md](rest-api.md)), MCP through the tunnel
  ([agent-and-mcp.md](agent-and-mcp.md)).
- Desktop: the built-in tunnel, or a tunnel the trader runs. Server: the
  trader's own domain over HTTPS; there is no built-in tunnel.

## Requirements

### Four ways in

- **FR-HOOK-01** An alert from TradingView or GoCharting is an ordinary API order: it is posted to `/api/v1` with the trader's API key in its body, and analyzer mode and Semi-Auto apply to it. (`src/pages/TradingView.tsx`)
- **FR-HOOK-02** The TradingView and GoCharting pages write the alert's message and address for the trader, and warn when that address can only be reached on this computer. (`src/pages/GoCharting.tsx`)
- **FR-HOOK-03** A Chartink alert has an address of its own for each Chartink strategy; that address is its only credential. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-04** A strategy webhook is held by its token, and a Flow webhook by its token and its secret. (`src-tauri/src/strategy/webhook.rs`)

### Chartink

- **FR-HOOK-05** The word BUY, SELL, SHORT or COVER in the alert name, or else in the scan name, decides what a Chartink alert does; without one of them it is refused. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-06** Only symbols the trader has mapped to a quantity and a product are traded; others in the alert are left out. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-07** BUY and SHORT open with the mapped quantity; SELL and COVER close what is held, whatever the mapped quantity is. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-08** An intraday Chartink strategy takes no alert before its start time and no entry after its end time; an exit is still taken after the end time. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-09** An intraday Chartink strategy is squared off once at its square-off time in IST, later on the same day when the computer slept through it, and never on the next day. (`src-tauri/src/chartink/mod.rs`)

### Protection

- **FR-HOOK-10** Until the trader signs in, and after signing out, every alert is refused with the reason and nothing is traded. (`src-tauri/src/services/core.rs`)
- **FR-HOOK-11** A caller that sends more than 100 alerts a minute is refused before its token is looked up. (`src-tauri/src/server/ratelimit.rs`)
- **FR-HOOK-12** Repeated wrong calls to one webhook lock it, whatever addresses they come from (a wrong secret, or for a strategy a caller outside its allowlist); the trader can unlock it in the app. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-13** A caller that guesses tokens spends its own failure budget only: a correct alert from the same address or through the same tunnel still works. (`src-tauri/src/server/ratelimit.rs`)
- **FR-HOOK-14** An alert that is too large is refused without being read. (`src-tauri/src/chartink/webhook.rs`)
- **FR-HOOK-15** A webhook's token, id or secret is never written to the traffic log or the list of unknown pages. (`src-tauri/src/server/envelope.rs`)
- **FR-HOOK-16** An address allowlist looks at the real caller: an address a caller writes into a header does not pass it, and calls through a tunnel are refused while the list has entries. (`src-tauri/src/server/source.rs`)

### The built-in ngrok tunnel

- **FR-HOOK-17** The tunnel is open only while the trader is signed in and has switched it on, and it closes when they sign out. (`src-tauri/src/services/tunnel/mod.rs`)
- **FR-HOOK-18** The tunnel opens only on the domain the trader saved, and every address the app shows uses that domain, also while the tunnel is down. (`src-tauri/src/services/tunnel/supervisor.rs`)
- **FR-HOOK-19** Only `/api/v1`, the webhooks, MCP and device sign-in can be reached through the tunnel; the app's pages, its sign-in and its settings cannot. (`src-tauri/src/server/tunnel.rs`)
- **FR-HOOK-20** A caller through the tunnel is never treated as a program on this computer, whatever it sends. (`src-tauri/src/server/source.rs`)
- **FR-HOOK-21** A tunnel that drops is opened again by itself; a refused authtoken or domain is told to the trader and not tried again until the settings change. (`src-tauri/src/services/tunnel/supervisor.rs`)
- **FR-HOOK-22** The ngrok authtoken is stored encrypted and is never shown again, sent back or logged. (`src-tauri/src/services/tunnel/settings.rs`)
- **FR-HOOK-23** A caller that is slow or stays connected is cut off, and an order it started is still finished. (`src-tauri/src/server/tunnel/serve.rs`)
- **FR-HOOK-24** A broker's sign-in that comes back through the tunnel is sent on to the app on this computer. (`src-tauri/src/server/tunnel.rs`)

### On a server

- **FR-HOOK-25** On a server the webhook addresses use the domain set by the installer; it cannot be changed from the app and there is no tunnel to switch on. (`src-tauri/src/server/routes/settings.rs`)
- **FR-HOOK-26** On a server each visitor is counted by its own address as the web server reports it, and only the web server that knows the shared secret may report one. (`src-tauri/src/server/source.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Alerts | 100 a minute for an address; for a strategy, Chartink or Flow webhook also 100 a minute for the webhook |
| Wrong credentials from one address | 10 a minute, then further wrong ones are refused at once |
| Lock of a Chartink webhook | 10 wrong addresses in 10 minutes, for 15 minutes or until the strategy is turned off and on |
| Lock of a strategy webhook | 10 calls from outside its allowlist in 10 minutes, until the trader unlocks it |
| Lock of a Flow webhook | 10 wrong secrets in 10 minutes, for 15 minutes or until it is unlocked |
| Size of a strategy or Chartink alert, or of a call to an automation | at most 16,384 bytes |
| Calls to an automation | 10 a minute and 30 runs an hour, whoever calls |
| Chartink orders | at most 10 a second; 1 second pause after each exit |
| Chartink orders waiting | at most 1,000 of each kind |
| Tunnel, connections at once | 128, the next caller is turned away |
| Tunnel, time for a request | 10 seconds for its headers, 10 for its body, 60 for the answer, 90 in all |
| Tunnel, tries to reconnect | after 1 second, then with longer pauses up to 30 seconds |

## Different from OpenAlgo web

- The tunnel serves only the routes a program outside needs. OpenAlgo web
  exposes its whole site through ngrok; here the pages stay on the trader's
  computer.
- The tunnel does not open on a changing address, because an address that
  changes breaks every alert set up with it.
- The keyword of a Chartink alert is read from the alert name first, because
  that is where the pages tell the trader to write it.
- Webhooks are locked after repeated wrong calls, because a desktop has no web
  server in front of it that could do so.
- Alerts are refused while the trader is signed out, because the keys needed
  to trade are locked then.

## Related

- Scenarios: [webhooks.feature](../bdd/webhooks.feature)
- User guide: [TradingView](../userguide/16-tradingview-integration/README.md),
  [Chartink](../userguide/18-chartink-integration/README.md),
  [GoCharting](../userguide/19-gocharting-integration/README.md)
- [server-build.md](server-build.md), [sign-in-and-security.md](sign-in-and-security.md)
