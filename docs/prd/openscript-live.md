# OpenScript live runs

A trader who has written a strategy in OpenScript can let it trade: on a
symbol, at an interval, with a product and with its own inputs. That is a
deployment. While it runs, the script reads each new bar and its orders go to
the broker or to the sandbox. Runs are started and followed in the
**Strategies** panel of the charting terminal.

## Scope

- In: deployments, runs, the orders of a run, Pause and Stop, schedules, what
  happens after a restart, logs.
- Out: writing scripts, studies on the chart and backtests
  ([charting-terminal.md](charting-terminal.md)); strategies set up without a
  script ([strategy-module-rms.md](strategy-module-rms.md)).
- Desktop: a run lives in a hidden window of the app and ends when the app is
  quit. Server: a run lives in an engine inside `openalgo-server` and needs no
  open browser.
- A schedule is part of a deployment, but no screen sets one in 1.0.14: only
  the app's own route does.

## Requirements

### Deployments

- **FR-OSC-01** One script can have several deployments, each with its own symbol, interval, product and inputs, and each with at most one run. (`src-tauri/src/trading/runner/deployments.rs`)
- **FR-OSC-02** A run keeps the script and the inputs it started with; what the trader saves meanwhile applies from the next start. (`src-tauri/src/trading/runner/launch.rs`)
- **FR-OSC-03** A script without a compiled program is not started, and the trader is told so. (`src-tauri/src/trading/runner/launch.rs`)

### Which side a run trades on

- **FR-OSC-04** A run trades in the sandbox when analyzer mode is on at its start and at the broker otherwise; it keeps that side until it ends, also when the mode is switched. (`src-tauri/src/trading/runner/launch.rs`)
- **FR-OSC-05** A start is refused when analyzer mode cannot be read, instead of trading Live by mistake. (`src-tauri/src/trading/runner/launch.rs`)
- **FR-OSC-06** A Live run needs a connected broker, and its orders only go through the account it was started with. (`src-tauri/src/trading/runner/elsewhere.rs`)
- **FR-OSC-07** The broker cannot be switched while a Live run is going on. (`src-tauri/src/services/live_owner.rs`)

### Orders of a run

- **FR-OSC-08** Past bars are replayed without sending anything; orders are sent only for a bar that closes while the run is live. (`src/runner/driver.ts`)
- **FR-OSC-09** Every order of the script is sent once, also when the page asks again or its connection breaks. (`src-tauri/src/trading/runner/repeats.rs`)
- **FR-OSC-10** An order without an answer is shown as unconfirmed, is settled from the order book, and holds back new entries until then. (`src-tauri/src/trading/runner/reconcile.rs`)
- **FR-OSC-11** When an order has waited for its answer for about a minute, the trader is told in the run's log and on the Health page. (`src-tauri/src/trading/runner/page.rs`)
- **FR-OSC-12** Only the fills of the deployment's own orders, on the same side and account, count as its position; what the trader or another strategy holds in the same symbol does not. (`src-tauri/src/trading/runner/books.rs`)
- **FR-OSC-13** In Semi-Auto a run's orders wait in the Action Center; the run follows an approved order and treats a rejected one as rejected. (`src-tauri/src/trading/runner/approval.rs`)
- **FR-OSC-14** A quantity must come out as a whole number of units; a bracket order is not supported, sends nothing and ends the run. (`src-tauri/src/trading/runner/orders.rs`)

### Pause and Stop

- **FR-OSC-15** Pause ends the run and leaves its position and orders as they are. (`src-tauri/src/trading/runner/ending.rs`)
- **FR-OSC-16** Stop cancels the run's working orders, waits until they are finished, and then closes what the run holds, never more than the account holds. (`src-tauri/src/trading/runner/ending.rs`)
- **FR-OSC-17** When the closing order is refused, the run goes on and the trader is told that the position is still open. (`src-tauri/src/trading/runner/ending.rs`)
- **FR-OSC-18** A closing order that has not filled leaves the close pending: the run sends nothing new and Stop again does not send a second one. (`src-tauri/src/trading/runner/ending.rs`)
- **FR-OSC-19** A position left by a Sandbox run is never closed at the broker, and one left at one account is never closed at another. (`src-tauri/src/trading/runner/identity.rs`)

### When a run ends by itself

- **FR-OSC-20** Signing out, quitting the app, stopping the server and updating pause every run; no run starts again by itself, except by its schedule. (`src-tauri/src/trading/runner/mod.rs`)
- **FR-OSC-21** A run whose page stops answering is ended and the reason is in its log. (`src-tauri/src/trading/runner/mod.rs`)
- **FR-OSC-22** On a server, a run that loops without end, takes too much memory or needs too long for one bar is ended with a sentence that says why, and the other runs go on. (`src-tauri/src/trading/runner/embedded/limits.rs`)
- **FR-OSC-23** A server runs at most five scripts at once; the next start is refused with the number in the message. (`src-tauri/src/trading/runner/embedded/mod.rs`)

### Schedules

- **FR-OSC-24** A scheduled start happens at its time in IST, on its days, only when somebody is signed in and the exchange is open; one found more than five minutes late is not made up. (`src-tauri/src/trading/runner/schedule.rs`)
- **FR-OSC-25** A scheduled start that is refused raises an alert on the Health page with the reason, until the strategy starts. (`src-tauri/src/trading/runner/mod.rs`)
- **FR-OSC-26** A scheduled stop pauses the run: it does not close the position. (`src-tauri/src/trading/runner/mod.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Runs of one deployment | 1 |
| Runs at once on a server | 5 |
| Memory of one run on a server | 256 MB |
| Replay of past bars on a server | at most 120 seconds |
| One bar on a server | at most 5 seconds |
| Past bars replayed at a start | 5 days |
| New bars are looked for | every 10 seconds |
| Orders are followed | every 2 seconds |
| A silent page is ended after | 90 seconds |
| Stop waits for its closing order | 25 seconds, then the close is pending |
| Products | CNC, NRML, MIS |
| Inputs of a deployment | at most 64, each text at most 256 characters |
| Days of a schedule | Monday to Friday unless days are given |
| Orders kept | 180 days, longer while they still count for a position |
| Log file | at most 5 MB each, in `openscript_logs` |

## Different from OpenAlgo web

- A run is not a process of its own. On the desktop it is a hidden window, on
  a server an engine inside the app, so there is nothing to install.
- Switching analyzer mode does not stop a run: the run keeps its side, and its
  exit goes where its entry went.
- A position is bound to the broker account it was opened with, because the
  trader can sign in to another broker in the same app.
- A scheduled start that was refused is an alert on the Health page, not only
  a line in a log.

## Related

- Scenarios: [openscript_live_runs.feature](../bdd/openscript_live_runs.feature)
- [OpenScript guide](../openscript.md), [charting-terminal.md](charting-terminal.md)
- [orders.md](orders.md), [sandbox.md](sandbox.md), [server-build.md](server-build.md)
