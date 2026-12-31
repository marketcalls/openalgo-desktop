# The Agent's settings, carried from OpenAlgo web (2027-01-01)

The web's `/agent/config` at `59a10bb48`: sections with their own addresses,
one row per setting, the ChatGPT plan's sign-in and the connectors. This page
records what is carried, and where the desktop does otherwise and why.

## Sections and rows (#2580, #2684, #2864)

The settings are a list of sections beside the open one, each at
`/agent/config/<section>`, with the web's names, addresses and order. A section
appears once what it holds is built, so the desktop's list is shorter for now:
Models, Behaviour and limits, Trading, Web search and Voice. Engines, Usage,
Chat apps, Connectors and Move your agent join with their parts.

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
