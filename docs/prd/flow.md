# Flow

Flow lets a trader automate without writing code. They draw a workflow: a
trigger, then nodes that read prices, check conditions, place orders and send
messages. A workflow runs on a schedule, on a price, on an order update, on a
webhook, or when the trader clicks **Run Now**.

## Scope

- In: the editor, the node types, validation, the four triggers, runs and
  their history, the workflow's webhook, the HTTP Request node, import and
  export.
- Out: how a webhook reaches the app from outside ([webhooks.md](webhooks.md)),
  the message channels themselves ([messaging.md](messaging.md)), risk
  managed strategies ([strategy-module-rms.md](strategy-module-rms.md)).
- Both builds. On the desktop a trigger works only while the app is open; on a
  server as long as the server runs.

## Requirements

### Drawing a workflow

- **FR-FLOW-01** The editor offers the 63 node types of OpenAlgo web, and every type it offers can be drawn, checked and run. (`src-tauri/src/flow/validator/catalog.rs`)
- **FR-FLOW-02** Leaving the editor with unsaved changes asks the trader first. (`src/pages/flow/FlowEditor.tsx`)
- **FR-FLOW-03** A workflow that is not complete is not activated and not run: the trader gets the first fault in words, with the node it belongs to. (`src-tauri/src/flow/validator/mod.rs`)
- **FR-FLOW-04** A saved change to the trigger of an active workflow takes effect at once; when the new trigger cannot be set, the workflow is made inactive and the editor says so. (`src-tauri/src/flow/service/activation.rs`)

### Running

- **FR-FLOW-05** A workflow runs once at a time: a trigger that comes during a run is refused, not queued. (`src-tauri/src/flow/executor/mod.rs`)
- **FR-FLOW-06** A node that fails stops its own branch; the other branches go on and the reason is in the run's log. A Multi-Leg node of which only some legs were placed fails the run too, but the nodes after it go on: they may be the stop or the square-off of those legs. (`src-tauri/src/flow/executor/walk.rs`)
- **FR-FLOW-07** A condition that cannot be decided, because a price or a book could not be read, takes neither the true nor the false branch. (`src-tauri/src/flow/executor/walk.rs`)
- **FR-FLOW-08** A workflow that runs in circles is ended at a fixed number of steps. (`src-tauri/src/flow/executor/mod.rs`)
- **FR-FLOW-09** Every run is kept with its log; a run cut off because the app closed is marked as not finished when the app opens again. (`src-tauri/src/flow/store/executions.rs`)
- **FR-FLOW-31** In Live mode Run Now asks first, naming the workflow and that it can place real orders; in analyzer mode it runs at once. The mode is the server's, read at the press and again just before the run, and a switch in between asks again. The run keeps no mode: each order goes where the mode says when it is sent. A trigger never asks. (`src/components/desktop/FlowRunNow.tsx`)

### Orders

- **FR-FLOW-10** An order node follows analyzer mode and Semi-Auto as any API client does, and its order carries the workflow's name as strategy unless the node names another. (`src-tauri/src/flow/contract/node.rs`)
- **FR-FLOW-11** An order with a field that is still an unfilled placeholder is not sent. (`src-tauri/src/flow/executor/walk.rs`)
- **FR-FLOW-12** An order whose answer was lost is not sent again by the workflow, and its branch stops, except after a Multi-Leg node of which another leg was placed (FR-FLOW-06). (`src-tauri/src/flow/nodes/orders.rs`)
- **FR-FLOW-13** A Close Positions node that names a symbol closes that symbol only; in Semi-Auto it is refused. (`src-tauri/src/flow/nodes/internal.rs`)

- **FR-FLOW-32** Strategy P&L answers for the workflow's own trades in the mode OpenAlgo is in, and says which mode that is; without the position book it is an error, never a zero. (`src-tauri/src/flow/nodes/books.rs`)

### Triggers

- **FR-FLOW-14** A workflow has exactly one trigger: a schedule, a price alert, an order update or a webhook. (`src-tauri/src/flow/validator/structure.rs`)
- **FR-FLOW-15** Schedules run in IST: once, daily, weekly or at an interval, and on request only in the market hours of an exchange. (`src-tauri/src/flow/triggers/scheduler.rs`)
- **FR-FLOW-16** A scheduled time that passed while the app was closed or the computer slept is run only within 60 seconds of it, and otherwise left out. (`src-tauri/src/flow/triggers/scheduler.rs`)
- **FR-FLOW-17** When the app starts, the triggers of active workflows are set again; a workflow whose trigger cannot be set is made inactive. (`src-tauri/src/flow/triggers/restore.rs`)
- **FR-FLOW-18** While the trader is signed out no trigger runs a workflow: the skip is written to its history with the reason and the workflow stays active. (`src-tauri/src/flow/triggers/runs.rs`)
- **FR-FLOW-19** A trigger that is to run once makes its workflow inactive after it ran. (`src-tauri/src/flow/triggers/price_monitor.rs`)
- **FR-FLOW-20** A price alert is judged on real prices only: a price of zero or a refused quote does not run the workflow. (`src-tauri/src/flow/triggers/price_monitor.rs`)

### Webhook

- **FR-FLOW-21** A workflow's webhook runs it only when the webhook is on, the workflow is active and the alert carries the workflow's secret. (`src-tauri/src/flow/service/webhooks.rs`)
- **FR-FLOW-22** The fields of the alert can be used in the workflow; its secret cannot be read there. (`src-tauri/src/flow/service/webhooks.rs`)
- **FR-FLOW-23** Ten wrong secrets lock the webhook, also for the right one, until the trader makes a new secret, switches the webhook off and on, or 15 minutes have passed. (`src-tauri/src/flow/service/webhook_guard.rs`)
- **FR-FLOW-24** Neither the webhook's token nor a secret in its address is written to a log. (`src-tauri/src/flow/service/webhooks.rs`)

### HTTP Request node

- **FR-FLOW-25** The HTTP Request node reaches public addresses only: this computer, the trader's network and the address of a cloud machine's own settings are refused, and a name is held to the address that was checked. (`src-tauri/src/flow/nodes/http/guard.rs`)
- **FR-FLOW-26** The node does not follow a redirect, and it gives up on an answer that is too large or too slow. (`src-tauri/src/flow/nodes/http/client.rs`)
- **FR-FLOW-27** The node sends its request in analyzer mode too. (`src-tauri/src/flow/nodes/http/mod.rs`)

### Import and export

- **FR-FLOW-28** A workflow exported from OpenAlgo web is imported unchanged and can be exported again in the web's format; older node settings are brought up to date and the trader is told which. (`src-tauri/src/flow/service/transfer.rs`)
- **FR-FLOW-29** An imported workflow is inactive, has its own new webhook address and secret, and "(imported)" in its name. (`src-tauri/src/flow/service/transfer.rs`)
- **FR-FLOW-30** A workflow and its export never hold the API key; runs use the trader's current key. (`src-tauri/src/flow/store/workflows.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Node types | 63 |
| Nodes and connections of a workflow | at most 500 and 1,000 |
| Depth of a run, nodes visited in a run | at most 100 and 500 |
| Schedule grace | 60 seconds |
| Price alerts checked without a live price | every 5 seconds |
| Delay node | at most 5 minutes |
| Wait Until node | at most 30 minutes ahead |
| Run that waits longer than | 10 seconds is answered at once and goes on in the background |
| Runs kept for a workflow | the newest 500, for 30 days |
| Webhook calls | 100 a minute for an address and for a webhook |
| Webhook lock | 10 wrong secrets in 10 minutes, for 15 minutes |
| HTTP Request node, time | 30 seconds unless set, at most 60 |
| HTTP Request node, answer | at most 5 MB |

## Different from OpenAlgo web

- The API key is not stored with a workflow, so a new key needs no new
  activation.
- Wrong secrets lock a webhook, because the address may be open to the
  internet through a tunnel.
- The HTTP Request node connects only to the address it checked, so a name
  cannot point to the trader's own network after the check.
- A schedule missed by more than a minute is left out: a desktop is closed at
  night, and an old order is not wanted in the morning.
- A Close Positions node with a symbol closes that symbol. The web closed
  every position.
- Run Now asks first in Live mode. On the web one press sends the workflow's
  real orders.

## Related

- Scenarios: [flow.feature](../bdd/flow.feature)
- [Flow chapter of the user guide](../userguide/21-flow-visual-builder/README.md)
- [Import format](../prompt/flow-import-format.md)
- [webhooks.md](webhooks.md), [messaging.md](messaging.md), [orders.md](orders.md)
