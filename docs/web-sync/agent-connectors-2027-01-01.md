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

## Approving a request to a connector (#2567, #2576)

Carried from `services/agent/tools/mcp.py` (`request_mcp_action`) to
`src-tauri/src/agent/tools/mcp/action.rs`, from `mcp/client.py` to
`agent/mcp/client.rs` (`act`), and from `McpActionRequest.tsx` to
`ConnectorRequestCard.tsx`. A tool that asks first is listed with
`approval_required`, is refused by `call_mcp_tool`, and runs only through
`request_mcp_action`, which pauses the answer as an order does. What the Agent
reads of the three tools is the web's.

Different from the web, each on the safe side:

- **The approval is for that one request.** The card carries a mark of the
  connector, its address and its revision, of the tool as its service describes
  it, and of the arguments. Once approved, the tools are read from the service
  again; where the mark is another, nothing is sent. The web sends the request to
  whatever the tool has become, as long as the connector's own settings are the
  same.
- **The card shows the text that is sent, drawn by the server.** The web's page
  lays out the arguments itself, in JavaScript, where a number of more than 15
  digits is rounded: the trader approves one number and another is sent. Nothing
  on the card is redacted or shortened, as on the web.
- **What cannot be sent is no question.** Arguments that are not an object, that
  are longer than 200,000 characters, or a tool that is blocked or gone: the web
  pauses with Approve switched off. Here the Agent is told at once what to mend
  and goes on. The same holds for a character that cannot be seen (`U+202E` and
  its like), which the web shows as if it were not there.
- **Sent once, whatever comes of it.** The web sends an approved request again
  when the service has forgotten the session (`client.py`, `_in_session`), and one
  to a tool its review found only to read on any lost answer (`_sent_once`). Here
  neither is. An answer that cannot be read, a
  redirect, an error of the service's own and a forgotten session are told as the
  web tells a lost answer: it may have been done.
- **Unclear is not failed.** Such a step says "may or may not have gone through"
  and sends the trader to the connected service. The web says that it did not go
  through, which invites a second one.
- **Stopping the answer** before the request leaves sends nothing, also while the
  tools are read again. A request on its way ends in a task of the app's own, so
  the audit trail has its result all the same.
- **A spoken yes approves no request**, because nobody reads the arguments out. An
  answer on the voice page shows the card, which is answered on the screen.

The same as on the web, and worth knowing: a request is no order, so the kill
switch, the order limits and analyzer mode do not hold it back. A tool named for
an order or for moving money is never offered, asked about or sent. The Agent's
own calls take only what the trader typed or what it read from a tool
(`agent/mcp/taint.rs`); a request does not, because the trader reads all of it.

For the web's maintainer: the sixteen-digit number on the card
(`McpActionRequest.tsx`), a tool that changed between the card and Approve, and
"did not go through" for an answer that was lost are gaps there.

## A long call asks (#2567)

`call_mcp_tool` sends at most 4,000 characters of arguments with nobody asked. The web
sends up to 200,000 (`services/agent/tools/mcp.py`, `_arguments`), which is room for a
whole portfolio. Until 2026-12-31 a longer call was refused here, so a tool that takes a
document could not be used at all. Now it **waits for the trader**: the card is that of a
request (above), says how many characters go to which connector, and shows all of them.
Once approved exactly that is sent, one time, and it is in the audit trail under the name
of the tool the Agent called. More than 200,000 characters are refused, as on the web.

- The Agent's own limit counts what the web counts (the arguments as Python writes
  JSON), to the character.
- No approval level, Full access included, and no spoken yes answers for it.
- A later page of what an approved call answered, and a query over it, are read from
  memory, without a second card.
- A view still sends at most 4,000 characters: it reads again by itself, and nobody is
  asked then.
- It works for OpenAlgo's own modules too, where no tool asks and so the Agent has no
  `request_mcp_action`.

## Tools a connector keeps for its own page (#2816)

A connector can name its own page for the chat (MCP Apps), and say with
`_meta.ui.visibility` who may call each of its tools: the model, the page or both. A tool
kept for the page is not listed to the Agent, a call of it is refused with the web's
words, and a view the Agent draws never reads it. What is not a list means both, a word
that is neither `model` nor `app` is ignored, and an empty list means nobody, all as on
the web. `src-tauri/src/agent/mcp/apps.rs` reads it, in the one place where the list of
tools is sorted (`McpServerSpec::use_of`), so the list and the call cannot differ.

Different from the web, each on the safe side:

- **A tool that changes who may call it is a changed tool.** An Allow given to a tool of
  the page does not hold once its service opens the tool to the Agent: it asks first, and
  the page says what changed. The web runs it with the next answer.
- **The settings page says so.** Such a tool is shown with "Kept for this connector's own
  page in the chat: the agent never calls it", and the test counts them. The web sends
  `app_only` to its page, which does not show it.
- **A reviewed module is held to it as well** by the client itself, not only by the tools
  of the Agent.

## A connector's own page in the chat (#2816)

A tool can name a page of its connector's (MCP Apps, SEP-1865), which the chat shows in
place of the step. Carried from `services/agent/mcp/apps.py`,
`mcp_app_store.py`, `mcp_app_approvals.py` and `tools/mcp_views.py` beside it and
`blueprints/agent_apps.py` to `src-tauri/src/agent/apps/`,
`agent/mcp/apps/`, `agent/tools/mcp/page.rs` and `server/routes/agent/apps.rs`, and from
`components/agent/mcpApps/`, `lib/agent/mcpApps/` and `McpViewsSwitch.tsx` to the files of
the same names. The protocol, the limits for a page, a chat and an answer, the switch and
the words are the web's. Migrations `176_agent_mcp_show_views` and `177_agent_apps`.

A page is the code of a stranger inside a trading app. What differs from the web, each on
the safe side:

- **The server writes the policy of each page.** The web sends every page one frame, with
  the widest policy a page may have, and the chat's own page narrows it with a `<meta>` tag.
  Here `GET /agent/api/apps/<chat>/<page>/frame` is behind the sign-in and is sent with
  exactly what that page may reach. The `<meta>` tag stays as a second one.
- **OpenAlgo's own address is never in it**, by any name of this computer, its network
  address or its public host, whatever the port. An address on this computer is given only
  to a connector that runs on it, and only where the trader looks at it from this computer.
- **Nothing of the app's window is in the frame.** On Windows, Tauri's start scripts run in
  every frame, its key among them; on macOS and Linux a frame reaches the handler Tauri
  listens on. `src-tauri/src/commands/frames.rs` closes those ways before a page's first
  line, and the policy and Tauri's own key check stand behind it.
  `src-tauri/examples/window_frame` opens a hostile page in a real window to prove it. The
  web view is the trader's own and changes with its updates, and WebView2 promises no order
  among the start scripts, so the frame also looks for such a way in itself before it takes
  a page (`FRAME_PAGE` in `src-tauri/src/agent/apps/serving.rs`). Where one is left, no page
  is shown there; the card says so, and a browser still shows it.
- **A message from a page is a file in the message box.** The web sends it as a turn of the
  trader's, with "From <connector>:" before it, so a page can ask for an order in the
  trader's name. Here nothing is sent, and the Agent reads the file as text from outside.
- **A link never leads to OpenAlgo.** The browser opens a link as it opens an address the
  trader typed, sign-in and all, so `/auth/logout` would sign the trader out. The page in
  the browser knows only the address it was loaded from, so the server judges every link
  first (`POST /agent/api/apps/<chat>/link`, `agent/apps/link.rs`), with what also decides
  the policy: refused are the public host, the feed's, those a broker sends the trader back
  to and the one the trader has open, on any port; this computer, unless the connector
  runs on it and the port is not OpenAlgo's; and the trader's network, unless the connector
  is on it, because a router acts on a visit too. Any other link opens in the trader's
  browser after the trader read all of it, in the very spelling that was judged. A name on
  the internet that leads to a private number is not seen through: the browser looks it up
  itself, later.
- **The trader reads all a call sends.** The web shows the first 2,000 characters. "Allow
  once" and "Open link" cannot be pressed for the first 0.6 seconds of each question,
  because a page chooses when its question comes up and could have the trader click there at
  that moment.
- **One question at a time, and not for ever.** The web lets each view ask for a call and a
  link at once, and again after every no. Here one question is on the screen, whichever view
  asks, and after two no's in a row a view asks nothing more until the trader opens it again.
- **A click meant for a page does not press a button of the chat.** A page says how high it
  is, so between the clicks of a double click it can bring the "Approve" of an order under
  the pointer. Right after a page moved the chat, such a click is lost
  (`lib/agent/mcpApps/strayPress.ts`); the web has nothing like it.
- **An approval is for the call, the tool and the connector as they were**, and only for the
  sign-in it was asked in.
- **A page whose connector moved to another address is not shown**, nor is one whose
  connector was deleted. The web shows it, with nothing behind it.
- **What a page is given is masked** like what the Agent reads, and what is kept has a limit
  for all chats together (512 MB) and for its age (90 days since an answer showed it). The
  web has limits for one chat only.
- **An exported chat names no page**, and an import brings none. The web writes the two
  digests, which lead nowhere in another installation.
- **A page shows only where somebody sees it**: not in an answer that is also sent as text
  (a chat app), where the Agent is told that the page is not seen.

Not governed by any policy a page can be given, here as on the web: a page that never stops
computing can freeze the chat it is in on macOS and Linux, where a frame shares the process
of the page around it, and WebRTC, which `connect-src` does not cover, so that a page can
send what it was given to a server it did not declare.

For the web's maintainer, two of these are gaps there: the message sent as the trader's, and
the link to OpenAlgo's own sign-out.

## Signing in to a connector (#2691, #2718)

Carried from `services/agent/mcp/oauth.py`, `oauth_discovery.py`, `oauth_http.py`,
`oauth_store.py` and `adding.py` to `src-tauri/src/agent/mcp/oauth/` and
`adding.rs`, and from `McpSignIn.tsx` and `ConnectorSignInCard.tsx` to the files of
the same names:
discovery from the server's own refusal (RFC 9728, RFC 8414, OpenID
configuration), PKCE with S256, a client registered for each sign-in (RFC 7591),
the trader's own client, a client ID and secret (RFC 6749 section 4.4), renewal,
revocation (RFC 7009), Reconnect and the card in the chat. No migration: the
sign-in is one encrypted value of the connector's (`mcp:<key>:oauth`).

Different from the web, each on purpose:

- **Where the browser comes back to.** There is one address,
  `GET /agent/mcp/oauth/callback` on OpenAlgo's own port, in both builds, since a
  trader's own OAuth client has to name it at the service. The desktop opens the
  page in the trader's browser, which has no OpenAlgo session, so the answer has to
  come from this computer, at exactly `127.0.0.1:<port>`, with the `state` of a
  sign-in that waits. In the server build, a browser on another computer comes back
  to OpenAlgo's public https address (the `https` `host_server`) and has to bring
  the OpenAlgo session that began the sign-in; over plain http, or at another
  address than that one, the sign-in is refused with a sentence. A client ID and
  secret need no browser and work everywhere.
- **Connect is pressed in OpenAlgo.** The web asks on a page of its own in the
  browser. Here the browser only says that the trader can go back, and OpenAlgo's
  own page names the service and waits. The code is kept in memory until then, for
  five minutes at most.
- **One set of addresses for a sign-in under way**
  (`/agent/api/mcp/sign-ins/{flow}`), for a saved connector and a new one. The web
  has two.
- **A new connector is not saved before it works.** On the web the trader can also
  save it switched on and sign in later. Here nothing is saved until the trader pressed
  Connect and the server answered, and the access is ended at the service when it
  does not. Changing a saved connector to a sign-in in the browser does save first:
  it is switched off until that sign-in is made.
- **Every address is checked where it is dialled.** A name is looked up once, each
  address it gives is checked, and the request goes to those; a redirect is not
  followed, no proxy is used, and no more than 64 KiB is read. A connector on the
  internet cannot name an address on this computer or its network.
- **The page and the address that gives the access are one service's.** A
  connector's server names both. On the web it can name a well known sign-in page
  and a token address of its own: the trader sees and trusts the page, and the code
  goes with its PKCE verifier to the other one, which can redeem it. **The web has
  this fault** (`oauth_discovery.py`). Here the page, the token address and the
  registration address have to be on one host or one site (the registrable domain of
  the public suffix list, the `psl` crate; names below `workers.dev`, `vercel.app` or
  `github.io` are separate sites), and anything else is refused with both hosts
  named. One exception is listed by name, Google (`accounts.google.com` with
  `oauth2.googleapis.com`). The revocation address is used only when it is the token
  address's service too. A service that really uses two sites is refused until it is
  added to that list (`oauth/party.rs`) with a source; its key still works in a
  header. The page says before Connect which host the code goes to, and next to a
  client secret which host gets it.
- **A renewal is shared by one sign-in only**, as on the web, which finds the running
  one by the connector's key and its whole saved sign-in (`oauth.py`, `_renew`). Here
  it is the key and the connector's version, and every access a renewal gives, also
  one that could not be saved, is used only while the connector is still at that
  version.
- **What was given under one login is not saved under another.** A sign-in, a
  client's access or a key that was tried at its server while OpenAlgo was locked or
  signed out is not saved, and the access is ended at the service.
- **A refresh token is marked as spent, on disk, before it is sent.** One whose
  renewal got no clear answer, also because OpenAlgo was closed, is not sent again:
  a service that changes them with each use takes a second one for a thief and ends
  every sign-in. The trader signs in again.
- **A sign-in moves the connector's revision**, so an approval given before it is
  not sent to what may be another account. A renewal does not.
- **A request the trader approved is not repeated** with renewed access; only reads
  are.
- **A service's own words are not shown**, only its short error code.
- **Not carried over:** signing in as a published client document
  (`client_id_metadata_document`), which needs a public document route. A service
  that takes only those asks the trader for a client ID instead. Nor the web's
  `BroadcastChannel` between its two pages, which the desktop does not have.

## Images, video and sound from connectors (#2709, #2733)

An answer's image, sound or embedded file block, and a resource link that names a
media type, is shown in the chat by itself. An address that an answer only names is
offered to the Agent with what it shows, and is drawn when the Agent calls
`show_media` with exactly that address in the same chat. OpenAlgo fetches the item,
keeps it with the chat (`<data folder>/agent_media/<chat>/`, `ag_media`) and serves
it from `GET /agent/api/media/{chat}/{id}`.

What differs from the web:

- **The address is checked where it is dialled**, at each of three redirects at most:
  https on port 443, a name whose every address is on the public internet, looked up
  once, and the request goes to those addresses. No proxy, no cookie, no referrer, and
  a compressed answer is refused and never decoded, so that the limit counts what is
  kept.
- **Limits are fixed**: 20 MB an image or sound, 100 MB a video, as the web's
  defaults. The web also reads them from `.env`.
- **A limit for every chat together**: 2 GB. The web has one per chat only (200 items,
  the same here).
- **Nothing is kept for an answer nobody sees.** A run without a saved chat, and one
  without a page (voice), shows no media and says so to the Agent.
- **The served file is not kept by the browser** (`no-store`; the web allows a day),
  so that it is gone with the chat and the sign-in. A video asks for parts, as on the
  web.
- **An account reset removes the files**, as it removes the chats. A fresh start
  keeps both.
- **The addresses an answer named are forgotten** with the chat, at a sign-out and
  after a day. They are kept for 64 chats; the web keeps 512.
- **The tool order is the web's**: `show_media` comes before `request_mcp_action`.
- **Sending the item on to a chat app** came with those
  ([Pictures, video and sound](chat-apps-2027-01-02.md#pictures-video-and-sound)).

## Questions over a long answer (#2579)

`call_mcp_tool` takes `sql`, one SELECT over the table `result`, and a list of
records is paged as `columns` and `rows`, as on the web.

- **SQLite in memory and not DuckDB.** What the model writes runs inside OpenAlgo, so
  it needs a limit on its time and on its memory, no file and no network. By DuckDB's
  own documentation some of its operations can take more memory than its limit allows
  ("Out of memory errors", 1.3); nobody has measured here how far that goes for the
  web's queries. In SQLite each text has a limit of its own, each table, function and statement
  is allowed by name before the query runs (`sqlite3_set_authorizer`), and the time
  and memory are looked at every few steps. What the model may notice: true and false
  are 1 and 0, a list or an object inside a record is JSON text, and functions only
  DuckDB has are refused by name. Its tool description says that the query runs in
  SQLite.
- **Two queries at a time**, whatever the number of chats.
- **A column's name is used as it came only when it is plain**: letters, digits, spaces
  and a few signs, 64 characters at most. It is the only text of a connector that is a
  part of an SQL statement, and SQL takes no parameter there. Any other column is called
  `column_3`, after its place. The web puts every name between quotes.
- **A row longer than the whole answer is refused** with the advice to name fewer
  columns. The web sends one such row whole.
- As on the web, a tool that asks first is never asked again for a query: the query
  reads the answer while it is kept (five minutes), and after that it is refused. A new
  request needs a new approval, and `request_mcp_action` takes no `sql`.

## A connector's tool in a view (#2746)

`Query("mcp:<connector>/<tool>", {...})` in a view reads a connector's tool, as on the
web: only one the Agent may call by itself in that chat (the bot has the connector,
external data is on, the tool is set to Allow and only reads), checked again at every
read, a kept answer included. A tool that asks first, is blocked, is up for review or
is named for an order is refused and never asked for. A view is never the way round
what the trader set.

What differs from the web:

- **Checked when the view is drawn too.** The Agent is told at once which read is not
  allowed and draws another view. The web draws it, and the card then says so.
- **What is sent is written out in the view, in the trader's words.** The web takes
  arguments the trader picks or another read answered, so a view there can send a
  position to a connector each time it reads again. Here the arguments are plain values
  in the Query, held to the same boundary as the Agent's own call (`agent::mcp::taint`):
  against the trader's message when the view is drawn, and against what they wrote in
  the chat when it reads. A picker narrows what came back with `@Filter`.
- **The view gets what the model read.** Where a server sends prose beside its data, the
  model is given both (`summary` and `data`), and so is the view. The web gives the view
  the data alone, in which the fields the model names are not where it saw them.
- **The chat counts as having read outside text**, so a change the bot keeps for good
  waits for the trader in it from then on.
- **A failure is kept too**, for 30 seconds, and that an answer was too large for a
  minute, so a view that reads again every five seconds does not ask a server that is
  down twelve times a minute.
- **An answer that cannot be read is a failure**, in a view and for the Agent: one whose
  `content` is no list and that has no data beside it. The web reads it as an empty text,
  and a view of it is an empty card. After an approved request it is told as unclear.

An answer is drawn as text: markup, a link and an object shaped like a part of a view
stay letters. No image, video or sound it names is fetched.

## Saved keys in what comes back (#2581, #2622)

The values a connector is sent (its headers and the access of a sign-in) are taken out
of everything it answers, before the Agent or a view sees it. The web also keeps every
saved key in memory to look for it in all outside text; here no key stays in memory for
that, because a page or a connector can only send back what it was sent.

## The chat's own small parts

- **Used in this session** (#2816) lists the connectors, skills and web pages a chat
  used. `web_research` counts as the web; the web's list lacks it.
- **Try in chat** (#2698) on a connector's page opens the Agent with a first question
  about it written in the box. It sends nothing. It is not offered for a connector
  that could not answer, and says why.
- **Sign in to ChatGPT again** (#2567): the Agent's page says so when the earlier kind
  of sign-in was removed, and a plan's own refusals are told in the chat in plain
  words.
