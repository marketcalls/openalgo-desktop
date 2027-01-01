# The Agent's settings, carried from OpenAlgo web (2027-01-01)

The web's `/agent/config` at `59a10bb48`: sections with their own addresses,
one row per setting, the ChatGPT plan's sign-in and the connectors. This page
records what is carried, and where the desktop does otherwise and why.

## Sections and rows (#2580, #2684, #2864)

The settings are a list of sections beside the open one, each at
`/agent/config/<section>`, with the web's names, addresses and order. A section
appears once what it holds is built, so the desktop's list is shorter for now:
Models, Behaviour and limits, Trading, Connectors, Web search and Voice. Engines,
Usage, Chat apps and Move your agent join with their parts.

An address that names no section shown opens Models, and the server answers it
with 404 as the web's does (`src-tauri/src/server/spa.rs`, whose list a test
compares with `src/components/agent/config/sections.ts`).

Different from the web:

- **Trading** also holds the kill switch and the order limits, which the web
  keeps behind its settings API. The kill switch is a switch in the row, never
  behind a button, and one that cannot be read shows as unknown, not as
  released.
- **Behaviour and limits** holds your own instructions and the reasoning used
  when neither the chat nor the model says; the web has no screen for either.
- **Models:** both dialogs check a model's address with the server's own rule,
  a local server with the OpenAI protocol needs no key, and no text names the
  library behind the web's catalogue. A provider's tile is its first letter in
  neutral colours, as on the web (#2567).
- **Web search:** a chosen DuckDuckGo stays first, so the row names it even
  with a key stored for another provider.

## Sign in with ChatGPT (#2567 and what followed)

The desktop signed in with a device code on another program's registration and
sent the plan's requests to that program's address. The web gave that up, and
so does the desktop: OpenAI's documented sign-in for open-source tools, the
plan's requests to `https://api.openai.com/v1`, and the models OpenAI lists for
the plan. Carried from `services/agent/chatgpt_oauth.py`, `chatgpt_plan.py`,
`chatgpt_models.py`, `chatgpt_transfer.py`, `scripts/chatgpt_sign_in.py`
(unchanged) and the page's `ChatGptSubscriptionPanel.tsx` to
`src-tauri/src/agent/chatgpt/` and the same page file. The request bodies are
held to the web's own output (`scripts/agent/capture_plan_request.py`,
`tests/fixtures/agent/plan_request.json`), and the sign-in's answer to the
web's fixture (`src/api/fixtures/chatgpt-login-reply.json`), which both sides
read.

A trader signed in the old way signs in once more. Migration 122 deletes the old
sign-in, and the section says that it was removed; the plan's models stay in
the list.

Different from the web:

- **The callback's port is always one the system picks.** The web tries 1455
  first and falls back; OpenAI's page lets only the port vary.
- **A browser on another device** is asked to sign in on the computer OpenAlgo
  runs on. The web's sign-in tool, the import code and the public upload exist
  only in the server build, so the desktop app gets no new public route. The
  status carries `sign_in_tool` for the page to know.
- **The page reads the status every two seconds** while a sign-in is waited for
  or an import code is valid. The web pushes `agent_sign_in`; the desktop sends
  no Agent events yet.
- **A renewal belongs to the app, not to the request that needed it**, so a chat
  turn that is stopped cannot lose a refresh token that was already spent. One
  that ends after the trader disconnected or signed in again is dropped.
- **A second start while the first still asks OpenAI for its page** answers
  `reused` with no address, and the page shows it as waiting.
- **The list of plan models is read again** once the plan is signed in or out;
  the web's page can show the list from before for ten minutes.
- **A wrong import code** spends its caller's failure budget; the web limits the
  route per address for everyone behind it.

Not carried: the chat page's banner that asks to sign in again
(`ChatGptSignInAgainBanner.tsx`, with the chat page), and the web's
`scripts/chatgpt_plan_probe.py` and `chatgpt-plan-models` skill, which make real
requests on a developer's plan.

## Connectors (#2567, #2594, #2693, #2698)

Carried from `services/agent/mcp/` (`store.py`, `adding.py`, `manage.py`,
`modules.py`, `registry.py`, `tool_names.py`, `server_info.py`, `client.py`,
`prompt.py`) and the connector routes of `blueprints/agent.py` to
`src-tauri/src/agent/mcp/`: the list, what a server says of itself, adding one
in two steps, the headers it sends, its switch and its test. The rules on tool
names are held to the web's own two lists of names, and to every name NSE's
servers list (`tests/fixtures/agent/nse_tool_names.json`). A request that may
have arrived is never sent again (#2693).

**NSE India's two servers are back and on from the start**, as on the web. The
desktop took them out on 2026-10-09 because they stalled; a server that stalls
is now paused, and its switch and the connectors switch are the trader's.

The pages are the web's (`src/components/agent/config/Mcp*.tsx`, `mcp*.ts`,
`src/api/agentMcp.ts`), at the web's addresses: the cards, one connector's page
at `/agent/config/connectors/<module or custom>/<name>`, and the dialog that adds
one in two steps, with a pasted configuration read in the page.

Not carried yet, so not shown: the permission for each tool (allow, ask, block)
with its approval card, signing in to a connector in the browser or with a
client of the trader's own, `sql`, pictures and views a tool returns, modules
other than NSE India's with their logos and "Reviewed" marks, and "Try in chat",
which writes into the chat page's message box.

Different from the web:

- **Only a tool that says it only reads is offered** from a connector the trader
  added, and only when its name agrees. The web lets the trader allow the rest
  one by one; here they are listed as not used yet, on a **Tools** tab that
  stands where the web has Permissions. An order's or money's name is never
  offered on either.
- **A service that asks for a browser sign-in** is said to, and can be added with
  a key if it gives one out.
- **A connector is saved only after it answered.** The web's older route also
  saves one untested and switched off.
- **A saved header value stays with the server it was given for.** An edit to
  another scheme, host or port that keeps one is refused and asks for the value
  again; a new path on the same server keeps it. The web moves the saved value to
  the new address and sends it there with the next test
  (`mcp/store.py`, `update_custom`). The Configuration tab says so before it is
  sent (`mcpServerMove.ts`).
- **A connector is its row, not only its key.** The web starts every row at
  revision 0, so one deleted and added again under the same key could take a test
  or a call still running for the old one as its own. Here both have to match.
- **What is sent is bounded**: arguments are built from the trader's own words and
  what the tool's schema lists (`agent/mcp/taint.rs`), as before.
- **A name is checked again as each connection is made**, not only when it is
  saved, by the rule every model address goes through.
- **A connection that fails is explained for the trader's own service** ("its
  address may be wrong"), not as somebody else's fault.
- The list of connectors is kept in memory between changes
  (`docs/port/no-keychain.md`), because an answer is prepared where the database
  may not be waited for. A list that cannot be read switches every connector off,
  as on the web.

## Model keys and the server they belong to (different from the web)

An Ollama or OpenAI-compatible model goes to an address the trader enters. The
web keeps the key when that address changes and sends it to the new server with
the next test or question. The desktop does not. Providers with a fixed address
(OpenAI, Anthropic, and those reached by their prefix) are not affected.

For the web's maintainer, what to change and where:

- **The address and the key are saved together.** `create_model` and
  `update_model` in `blueprints/agent.py` write the row and the key one after the
  other, so a failure in between, or a question asked at that moment, pairs a new
  address with an old key. Here both are one database transaction
  (`agent/models/service.rs`), and a key that cannot be stored saves nothing. A
  registration refused as a duplicate no longer replaces the provider's key.
- **A model's own key stays with its server.** An edit to another scheme, host or
  port that brings no new key for this model answers 400 and asks for it. Another
  path on the same server keeps the key. The edit dialog says so first
  (`modelKeyServer.ts`).
- **The key is read together with the address.** A run keeps the address it began
  with. The web reads the row first and the key later (`builder.py`,
  `resolve_model` and then `build_model`), so an edit in between pairs the old
  address with the new key. The desktop reads the key again for each request
  (`resolver/mod.rs`, `StoredKey`), so the same could happen in the middle of an
  answer. One statement now reads the key and the model's address, and a model that
  has moved to another server is sent nothing: the answer ends with a sentence that
  says so.
- **A shared key belongs to one server.** `provider:<kind>` serves every model of
  a kind, so on the web a second Ollama or OpenAI-compatible server is sent the
  first one's key. Here the server is saved beside the key (`ag_secret.server`,
  migration 124) and the key answers for the models at that server only
  (`models/key_server.rs`, `ModelRow::answering_key`). A model at another server
  goes without a key until it is given its own; a shared key that other models use
  at another server is not replaced. After the update a key whose models are all at
  one server belongs to it. When they are at several, the key is kept but sent
  nowhere, and each model that used it says which server needs its key, except one
  on this computer, which goes on without. `GET /agent/api/models` has one field the
  web has not, `api_key_request`, with that sentence. The add and edit dialogs say whose server
  the saved key is, and save a key for another one for that model only
  (`modelKeyServer.ts`).
- **A test counts for what was tested.** The web's `record_model_test`
  (`database/agent_db.py`) writes the result on the row as it is when the provider
  answers, so a model that was moved, or given another key, while its test ran gets
  the old server's pass, and with it the default. Its connectors have a guard
  against this (`config_rev`), its models have none. Here the result is recorded in
  one transaction with a look at the model's address and its key
  (`models/probe.rs`, `record`); when either is no longer the one tested, nothing is
  recorded and the answer says to test again.

## Usage and the monthly spend limit

Carried: the switch for tokens and cost under an answer and the monthly spend limit
(marketcalls/openalgo#2616, #2656), both under Behaviour and limits, and the Usage
section with a week, its totals, who asked and who pays (marketcalls/openalgo#2614,
#2628, #2885). The ledger and the limit itself are the chat's part. Setting names,
routes, answers and the sentences are the web's.

What is different:

- **The charts are drawn with Plotly**, which the desktop has. The web uses
  `@openuidev/dashboard-library`, which the desktop does not, and one page is no
  reason to add it. The colours are the web's, and the table beside each chart has
  the same figures.
- **Bots are listed once there is one.** The web always lists them, so a desktop
  without chat bots would show a table with one line, "OpenAlgo".
- **"Not recorded" is explained only in a week that has some.** It is usage from
  before the source was kept, which a new desktop never has.
- The texts do not name engines, which the desktop does not have.
- A failure is told in the page's own sentence, not in the browser's (D-024).
