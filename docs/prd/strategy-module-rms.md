# Strategy module and risk management

The strategy module runs a trader's own strategies: a set of option, future or
cash legs entered together, or single legs opened and closed by signals from
outside. It watches the price of every leg and exits by the trader's rules. It
is used from the Strategy pages, over `/api/v1/strategy/` and by a webhook.

## Scope

- In: batch strategies (all legs start and stop together), signal strategies
  (`long_entry`, `long_exit`, `short_entry`, `short_exit`), risk rules per leg
  and for the whole strategy, schedules, the strategy webhook, history and
  profit and loss.
- Out: charts and scripts ([openscript-live.md](openscript-live.md)), Flow
  workflows ([flow.md](flow.md)), how webhooks reach the app
  ([webhooks.md](webhooks.md)), single orders ([orders.md](orders.md)).
- Both builds. On the desktop, risk rules and schedules work only while the
  app is open; on a server they work as long as the server runs.

## Requirements

### Setting up a strategy

- **FR-RMS-01** A strategy is a batch strategy or a signal strategy, has 1 to 10 legs, and a leg is an option, a future or a cash symbol. (`src-tauri/src/strategy/validate.rs`)
- **FR-RMS-02** Entries and exits are market orders; any other price type is refused when the strategy is saved. (`src-tauri/src/strategy/validate.rs`)
- **FR-RMS-03** An intraday strategy needs an entry time and an exit time, the exit after the entry. (`src-tauri/src/strategy/validate.rs`)
- **FR-RMS-04** A running strategy cannot be edited or deleted, and an edit made from an outdated copy is refused. (`src-tauri/src/strategy/store/management.rs`)

### Live and Sandbox

- **FR-RMS-05** A strategy runs with real money only after the trader has turned on "Live" for that strategy; without it a Live start is refused. (`src-tauri/src/strategy/engine/start.rs`)
- **FR-RMS-06** A start over the API must say `live` or `sandbox`; the mode is never assumed. (`src-tauri/src/server/routes/strategy_module.rs`)
- **FR-RMS-07** A run keeps the mode it started in: turning analyzer mode on or off neither sends a Live run's exits to the sandbox nor a Sandbox run's orders to the broker. (`src-tauri/src/strategy/dispatch.rs`)
- **FR-RMS-08** A Live run belongs to the broker account it was started with; its orders are never sent through another login. (`src-tauri/src/strategy/dispatch.rs`)
- **FR-RMS-09** A strategy's orders do not wait in the Action Center, also when the order mode is Semi-Auto. (`src-tauri/src/strategy/dispatch.rs`)

### Starting

- **FR-RMS-10** Every leg is resolved to a contract before anything is claimed or sent; one leg that cannot be resolved stops the whole start. (`src-tauri/src/strategy/resolver.rs`)
- **FR-RMS-11** Two starts at the same moment make one run and one set of entries. (`src-tauri/src/strategy/start_claim.rs`)
- **FR-RMS-12** What the trader changes while a start is waiting for a price counts: an edit, Live turned off, or the kill switch refuses that start. (`src-tauri/src/strategy/start_claim.rs`)
- **FR-RMS-13** Bought legs are sent before sold legs. (`src-tauri/src/strategy/engine/start.rs`)
- **FR-RMS-14** When every entry is refused, the run ends instead of standing open with no position. (`src-tauri/src/strategy/engine/start.rs`)

### Risk rules

- **FR-RMS-15** A leg can have a stop loss, a target and a trailing stop, in points or in percent; a strategy can have an overall stop loss, an overall target, a profit lock and a daily loss limit. (`src-tauri/src/risk/models.rs`)
- **FR-RMS-16** Every price is judged in the order it arrived, so a stop raised by an earlier high exits on the dip after it, also in a burst of prices. (`src-tauri/src/strategy/tick_feed/pending.rs`)
- **FR-RMS-17** Every stop, target and trailing decision comes from one set of rules that reads no network, database or clock. (`src-tauri/src/risk/mod.rs`)
- **FR-RMS-18** A price that is zero, negative or unreadable never changes a stop and never causes an exit. (`src-tauri/src/risk/position.rs`)
- **FR-RMS-19** A trailing stop and a locked profit only move in the trader's favour. (`src-tauri/src/risk/aggregate.rs`)
- **FR-RMS-20** With "trail to entry", a leg closed by its own stop moves the stops of the other legs to their entry prices; a leg the trader closes by hand does not. A leg whose own exit is under way is left out, and is moved if that exit does not close it. (`src-tauri/src/strategy/engine/exits.rs`)
- **FR-RMS-21** The daily loss limit counts the whole trading day of the strategy, earlier runs included, and stops the run. Live and sandbox runs are counted apart. (`src-tauri/src/strategy/engine/ticks.rs`)
- **FR-RMS-22** When a rule fires and nothing can be sent, the trader is told once for that episode, not at every price. (`src-tauri/src/strategy/engine/ticks.rs`)

### Orders and fills

- **FR-RMS-23** A stop loss and a manual close at the same moment send one exit. (`src-tauri/src/strategy/engine/exits.rs`)
- **FR-RMS-24** An order is written to the database before it is sent; an exit that cannot be written is not sent. (`src-tauri/src/strategy/engine/exits.rs`)
- **FR-RMS-25** A fill changes a leg once, however often and in whatever order the broker reports it, and the leg becomes the size that was filled. What an entry fills after part of it was closed is held beside what is left, and nothing is closed twice. When the broker refuses to cancel or change an entry, the trader is told what the leg still holds, whether it is watched, and how to close it. (`src-tauri/src/strategy/order_events.rs`)
- **FR-RMS-26** An exit goes out for the contract the run holds, not for one looked up again. (`src-tauri/src/strategy/engine/exits.rs`)
- **FR-RMS-27** An exit whose outcome is unknown is never sent again on its own: it stays reserved until the broker's books settle it. (`src-tauri/src/strategy/reconcile.rs`)
- **FR-RMS-28** A Live exit the broker's book does not show is held and listed on the Health page until the trader marks it as not placed, and that is refused while the books still show the order. (`src-tauri/src/strategy/reconcile.rs`)

### Stopping

- **FR-RMS-29** A run is over when its last exit has filled, not when the exit was sent. (`src-tauri/src/strategy/engine/stop.rs`)
- **FR-RMS-30** A stop whose exits were refused leaves the run open and its rules working. (`src-tauri/src/strategy/engine/stop.rs`)
- **FR-RMS-31** Stopping while an entry is still open cancels the entry, and exits it if it filled first. (`src-tauri/src/strategy/engine/stop.rs`)
- **FR-RMS-32** The kill switch locks the strategy's webhook first and then stops the run; a run that is still starting sends no further entry, not even when the stop cannot be read, and the answer says when a start is still in progress. (`src-tauri/src/strategy/engine/kill_switch.rs`)

### Schedules

- **FR-RMS-33** A scheduled start or stop runs once at its time in IST, at most 60 seconds late; a slot missed by more is dropped. (`src-tauri/src/strategy/scheduler.rs`)
- **FR-RMS-34** An intraday strategy is squared off at its exit time also when its schedule is switched off. (`src-tauri/src/strategy/scheduler.rs`)
- **FR-RMS-35** After the computer slept through its times, the square-off of the same day still runs and a missed start is reported, not made up. (`src-tauri/src/strategy/scheduler.rs`)

### After a restart

- **FR-RMS-36** A run with an open position is rebuilt from its orders and its last saved state, and its rules carry on; a run that was already flat is finished, unless an entry of it may still fill. (`src-tauri/src/strategy/recovery.rs`)
- **FR-RMS-37** A stop that was under way when the app closed carries on after the restart, with its reason. (`src-tauri/src/strategy/recovery.rs`)
- **FR-RMS-44** A strategy whose start was cut off before its run was opened is stopped at the next start of the app and can be started again; no order had been sent. (`src-tauri/src/strategy/recovery.rs`)

### Signals, webhook and history

- **FR-RMS-38** A signal that has nothing to do (a second entry, an exit with no position, a time outside the window) is answered as such and sends no order. (`src-tauri/src/strategy/signals.rs`)
- **FR-RMS-39** An entry signal against an open position closes that position first and then opens the new one. (`src-tauri/src/strategy/signals/entries.rs`)
- **FR-RMS-40** The webhook token is shown once, is stored only as a digest, and never appears in the event history. (`src-tauri/src/strategy/store/management.rs`)
- **FR-RMS-41** Webhook calls with a wrong or missing part, from an address not on the list, or without a Live opt-in are refused before any order; ten bad calls in ten minutes lock the webhook until the trader unlocks it. (`src-tauri/src/strategy/webhook/pipeline.rs`)
- **FR-RMS-42** Every start, stop, risk exit and webhook call is kept in the strategy's event history, and every order in its order history. (`src-tauri/src/strategy/store.rs`)
- **FR-RMS-43** Profit and loss, trades and positions are shown apart for Live and Sandbox and never added together. (`src-tauri/src/strategy/store/by_mode.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Legs in a strategy | 1 to 10 |
| Lots in a batch leg | at most 50 |
| Quantity of a cash leg | at most 1,000,000 |
| Option strikes | ATM, ITM1 to ITM50, OTM1 to OTM50 |
| Products | CNC, NRML, MIS |
| Risk units | points or percent |
| Schedule grace | 60 seconds |
| Price called stale after | 10 seconds, then asked for every 2 seconds |
| Alert for an exit that takes long | after 15 seconds |
| State saved | every 5 seconds, the newest 200 kept |
| Interrupted stop tried again | every 5 seconds |
| Trading day of the daily loss limit | starts at 03:00 IST |
| Webhook message | at most 16,384 bytes |
| Webhook calls | 100 a minute for an address and for a token |
| Same batch alert again | ignored for 60 seconds |
| Start after a stop by webhook | refused for 30 seconds |
| Webhook lock | 10 calls from outside its allowlist in 10 minutes, until the trader unlocks it |
| Addresses on the webhook's allowlist | at most 20 |

## Different from OpenAlgo web

- A bad call counts against the webhook and locks it, because on the desktop
  the address is reachable from the internet through a tunnel.
- An order with an unknown outcome has its own events and a row on the Health
  page, so that an exit is neither lost nor sent twice.
- A schedule missed while the computer slept is reported, because a desktop
  sleeps and a server does not.
- A sign-in to another broker is refused while a Live run is open, because the
  app has one broker login at a time.
- The daily loss limit counts Live runs and sandbox runs apart; the web adds
  them up, so a sandbox profit let a Live run lose more than its limit.
- The kill switch also ends a run that opens while it is being used, and a run
  that is still sending its entries sends no more; on the web both go on.

## Related

- Scenarios: [strategy_module_rms.feature](../bdd/strategy_module_rms.feature)
- [Strategy and risk reference](../prompt/strategy_rms_documentation.md)
- [webhooks.md](webhooks.md), [orders.md](orders.md), [sandbox.md](sandbox.md)
