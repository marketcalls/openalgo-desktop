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
