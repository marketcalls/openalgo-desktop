# The Agent's connectors, second part: permissions, approvals, sign-in and media

Web state `59a10bb48`. The first part (the list, adding one, its headers, its
test and its switch) is in
[agent-settings-2027-01-01.md](agent-settings-2027-01-01.md). This page says what
the second part carried and where the desktop differs on purpose.

## What each tool may do (#2698)

Carried from `services/agent/mcp/permissions.py`, `registry.py`, `manage.py` and
`store.py` to `src-tauri/src/agent/mcp/permissions.rs`, and from
`McpPermissions.tsx`: **Allow**, **Ask first** and **Blocked** for each tool, a
default for the connector, and one choice for a whole group. The columns are the
web's (`default_permission`, `tool_permissions`; migration
`135_agent_mcp_permissions`), and so are the fields and the sentences of
`PATCH /agent/api/mcp/servers/{key}`.

Different from the web, each on the safe side:

- **A tool that may act always asks.** The web lets the trader allow any tool not
  named for an action, and allows all of them when a connector is added. Here a
  tool of a connector the trader added can be set to Allow only while its service
  marks it as only reading (`readOnlyHint`) and not as deleting
  (`destructiveHint`). A service that marks nothing therefore asks before every
  use. The page says why on each such tool.
- **An Allow is for the tool as the trader saw it.** The web keeps an Allow
  however the service changes the tool, and a tool added later takes the default,
  which is Allow. Here the name, title, description, arguments and marks of every
  allowed tool are kept as one fingerprint (`tool_accepted`). A tool that is new
  or no longer matches asks first, at once and without a test, until the trader
  allows it again; the page says which. Only adding a connector accepts what its
  test lists; no later test does.
- **The page shows what the Agent is told, and a changed tool as it was.** The web
  saves 1,000 characters of a description for its page and no argument, while the
  Agent is given 2,500 and every argument, so a trader can allow words they were
  never shown. Here both come from one function (`agent/mcp/catalogue.rs`, `told`):
  the page has the whole text and the arguments, folded, and says where a text is
  cut for the Agent too. A changed tool is shown with what it said when it was
  allowed. What is saved is bounded (10,000 characters for a tool, 256 KB for a
  connector, and as much again for the earlier words); a tool that does not fit is
  not shown, and so cannot be allowed, and one allowed before loses that and is a
  new tool once it fits again. A character that cannot be seen is written
  out (`<U+202E>`) for the page and for the Agent. A name listed twice counts once.
  A required name that is no argument of the tool is passed on to neither; the web
  gives the Agent whatever a service wrote there.
- **Another address allows nothing by itself.** With a new address, its path alone
  included, the web drops every setting, keeps the default (Allow), and so runs a
  tool the trader had blocked. Here Blocked and Ask first stay, by the tool's name
  and also for one the new server lists only later; every Allow goes, and each tool
  asks until the trader allows it there.
- **A choice is for the list it was made from.** The page sends when that list was
  read (`tested_at`), and a change made from an older one is refused. The web's
  own requests, which do not send it, are answered as on the web.
- **Settings that cannot be read ask first.** The web reads a damaged map as no
  settings, so each tool takes the default.
- A module's tools were read by OpenAlgo's review, so neither the marks nor the
  fingerprint is asked of NSE India's tools. The trader can set them to ask or
  block them, as on the web.
- There is no older form of the setting to convert (`trusted_tools`): no released
  version of the desktop had one.

For the web's maintainer, four of these are gaps there:

- A service whose tool was allowed can change what the tool says and does, and the
  next answer uses it without asking.
- The page shows 1,000 characters of a description and no arguments
  (`manage.py`, `_tool_row`), less than the Agent is given.
- The `required` list of a tool's arguments may hold any text, which the Agent is
  given and nobody is shown (`tools/mcp.py`, `_compact_schema`).
- An edited address forgets a Block (`store.py`, `update_custom`), and the default
  of Allow then runs the tool.
