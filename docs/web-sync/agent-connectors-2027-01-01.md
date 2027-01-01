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
  allows it again; the page marks it "New" or "Changed". Adding a connector, or
  moving it to another address, accepts what its first test there lists.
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

For the web's maintainer: the second difference is a gap there. A service whose
tool was allowed can change what the tool says and does, and the next answer uses
it without asking.
