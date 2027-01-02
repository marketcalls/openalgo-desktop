# The Agent, the chart Assistant and MCP

Two ways to work with an AI model. The Agent is inside the app: the trader
asks in plain words, and it reads prices, positions and charts, and prepares
orders for the trader to approve. MCP is for an AI program the trader already
uses, such as Claude Desktop: the program connects to the app and uses its
tools. In both the model is never trusted with an order: rules it cannot
change decide what is sent.

## Scope

- In: the Agent page and its bots, the Assistant beside the chart, voice,
  models and their keys, web search, the Agent's order limits; the MCP tools, tokens, Remote
  MCP and its switch for orders.
- Out: what the chart itself can do
  ([charting-terminal.md](charting-terminal.md)), running a workflow or a
  script the Agent wrote ([flow.md](flow.md),
  [openscript-live.md](openscript-live.md)).
- Both builds. On a server every MCP caller counts as a remote one.
- What the trader writes and what the tools read is sent to the model
  provider the trader chose. A model on the trader's own computer keeps it
  there.

## Requirements

### Models

- **FR-AI-01** The Agent answers only once a model has passed its test; the first model that passes becomes the default. (`src-tauri/src/agent/models/store/mod.rs`)
- **FR-AI-02** A model can come from OpenAI, Anthropic, Ollama, any address that speaks the OpenAI protocol, or another provider by its name; one the app cannot reach is refused by name. (`src-tauri/src/agent/providers/mod.rs`)
- **FR-AI-03** Keys for models, web search and voice are stored encrypted and never shown again; the pages show a fingerprint. A model provider that quotes the key it was sent does not bring it into the log, the stored answer or the page. (`src-tauri/src/agent/models/secrets.rs`)
- **FR-AI-04** With a ChatGPT Plus or Pro sign-in the Agent runs on that plan, and shows such a turn as covered by it, without a price. (`src-tauri/src/agent/chatgpt/mod.rs`)
- **FR-AI-71** The trader signs in with ChatGPT on OpenAI's own page in the browser; OpenAlgo checks that OpenAI signed the answer for this install, keeps the sign-in encrypted, and shows no part of it. (`src-tauri/src/agent/chatgpt/signin.rs`)
- **FR-AI-72** Disconnecting deletes OpenAlgo's copy and asks OpenAI to withdraw the access; the account is remembered, and another one is refused until the trader removes it. (`src-tauri/src/agent/chatgpt/custody.rs`)
- **FR-AI-73** The sign-in starts only on the computer OpenAlgo runs on. The server build also takes one made on the trader's own computer, with an import code that works once. (`src-tauri/src/agent/chatgpt/transfer.rs`)
- **FR-AI-05** Model requests never go to a cloud machine's own data address and never follow a redirect. (`src-tauri/src/agent/providers/egress.rs`)

### Settings

- **FR-AI-82** The Agent's settings are sections, each with its own address; each setting is a row that says its state in one line. (`src/components/agent/config/sections.ts`)
- **FR-AI-83** The trader can switch on the tokens and the cost under every answer (off at first), and sees what the Agent used in any of the last 13 weeks: by day, by who asked and by who pays, as a chart or a table, with this month's spend beside it. Bots are listed once there are any. (`src/components/agent/config/UsagePanel.tsx`)

### Connectors

- **FR-AI-74** The trader can add a service the Agent reads data from. It is saved only once it has answered with exactly the address and headers given; the headers are stored encrypted and never shown again, and an edited connector is off until it passes a test. (`src-tauri/src/agent/mcp/adding.rs`)
- **FR-AI-75** A connector's tool that is named for an order or for moving money is never offered, and one that may change something never runs without the trader. (`src-tauri/src/agent/mcp/registry.rs`)
- **FR-AI-85** The trader says what each tool of a connector may do: run, ask first or nothing at all, one by one, for a whole group, or as the connector's default. Only a tool its service marks as only reading can be set to run. (`src-tauri/src/agent/mcp/permissions.rs`)
- **FR-AI-86** A tool runs without asking only while it is as it was when the trader allowed it: one that is new, or whose description, arguments or marks the service has changed, asks first until it is allowed again. The page shows every word the Agent is told of a tool, and a changed one beside what it said before; a tool too long to show cannot be allowed, also when it was allowed while it was shorter. After a change of the connector's address every tool asks first, and one that was blocked stays blocked. (`src-tauri/src/agent/mcp/permissions.rs`)
- **FR-AI-87** A connector's tool that asks first runs only after the trader approved the one request on the card: the connector, the tool and the whole text that is sent. No approval level and no spoken yes answers for it, and a request the card could not show whole is never asked about. When the tool, its connector or the address is another by then, nothing is sent and the trader is told. (`src-tauri/src/agent/tools/mcp/action.rs`)
- **FR-AI-88** An approved request to a connector is sent once. Stopping the answer before it leaves sends nothing; one on its way ends, and the audit trail keeps what came of it. When the service gives no clear answer, the trader is told that the request may have been done and where to look, and it is not sent again. (`src-tauri/src/agent/mcp/client.rs`)
- **FR-AI-89** The trader signs in to a connector on the page of its own service, or with a client ID and secret made there. OpenAlgo connects only after the trader has seen in OpenAlgo which service signed them in and pressed Connect, and saves a new connector only once its server has answered. The page the trader signs in at and the address the access comes from have to belong to one service, and OpenAlgo names both. What was given before the app was locked or signed out is not saved after it. A browser on another computer can do this only at OpenAlgo's public https address, with the OpenAlgo session it began with. (`src-tauri/src/agent/mcp/oauth/flow.rs`)
- **FR-AI-90** A connector's sign-in is kept encrypted and is sent only to the address it was made for. OpenAlgo renews it by itself, one renewal at a time, and access of one sign-in is never used for another; when its service ends it, nothing more is sent, and the chat and the connector's page say so and offer to sign in again. Signing out, another address, another way to sign in and deleting the connector end it at the service too. (`src-tauri/src/agent/mcp/oauth/tokens.rs`)
- **FR-AI-91** An image, a video or sound that a connector's answer marks as media is shown in the chat. An address that an answer only names is shown when the Agent picks exactly that one, in the same chat. OpenAlgo fetches an item over https from the public internet only, checks by its content that it is an image, a video or sound, and keeps nothing over 20 MB (a video: 100 MB). (`src-tauri/src/agent/media/`)
- **FR-AI-92** Kept media is loaded from OpenAlgo, by the signed-in owner of its chat only, and in a form that can be nothing but media. It goes with its chat and with an account reset. One chat keeps 200 items at most, and every chat together 2 GB. (`src-tauri/src/agent/media/store.rs`, `src-tauri/src/server/routes/agent/media.rs`)
- **FR-AI-93** The Agent can filter, sort and count the whole of a connector's long list in one step, without asking the connector again. Such a question reads that one answer and nothing else, changes nothing, and has a limit on its time and its memory. (`src-tauri/src/agent/tools/mcp/query.rs`)
- **FR-AI-94** A view can read a connector's tool that the Agent may call by itself in that chat, and no other: one that asks first, is blocked, is up for review or belongs to a connector the chat's bot does not have is refused when the view is drawn and at every read. It sends only what the trader wrote in the chat, asks the connector for the same thing once a minute at most, and shows the answer as text. (`src-tauri/src/agent/views/connector.rs`, `src-tauri/src/agent/openui/connectors.rs`)
- **FR-AI-300** A tool a connector keeps for its own page in the chat is never offered to the Agent, and a call of it is refused wherever the Agent could make one, a view it draws included. The connector's page in the settings says which tools these are, and a tool whose service changes who may call it asks first until the trader allows it again. (`src-tauri/src/agent/mcp/apps.rs`, `src-tauri/src/agent/mcp/listing.rs`)
- **FR-AI-301** A call to a connector with more than 4,000 characters of arguments waits for the trader, whatever the tool is set to. The card says how much is sent and to whom and shows all of it; once approved, exactly that is sent, one time. More than 200,000 characters are never sent. (`src-tauri/src/agent/tools/mcp/call.rs`)
- **FR-AI-302** A tool of a connector that has its own page shows it in the chat in place of the step, while the answer is written and when the chat is opened again. The card names the connector, goes to full screen and says what the page may load and reach. "Show its views in chat" on the connector's page switches its pages off. (`src-tauri/src/agent/tools/mcp/page.rs`, `src/components/agent/mcpApps/McpAppCard.tsx`)
- **FR-AI-303** Such a page runs apart from OpenAlgo: in a frame with no origin, which reads no cookie, storage or page of OpenAlgo's and does not reach the app's own window. Where the app window cannot keep a frame apart, no such page is shown in it, and the card says so. OpenAlgo decides what it may load and talk to, from what its connector declares. An address of OpenAlgo's is never among it, an address on this computer only for a connector that runs on it, and a device on the trader's network, by number or by a name of that network, only for the connector at it. No other page of OpenAlgo's may be framed. (`src-tauri/src/agent/apps/policy.rs`, `src-tauri/src/agent/apps/serving.rs`, `src-tauri/src/commands/frames.rs`, `src/lib/agent/mcpApps/frameHost.ts`)
- **FR-AI-304** Such a page reaches its own connector and nothing else: the tools the connector keeps for pages, each as the trader allowed it. A tool that asks first runs once, for exactly the call the trader read. No tool of OpenAlgo's, no order, no account and no setting can be reached from it. (`src-tauri/src/agent/apps/requests.rs`, `src-tauri/src/agent/apps/approvals.rs`)
- **FR-AI-305** Nothing such a page says counts as the trader's word. A message it writes is put into the message box as a file, and is sent only when the trader sends it. A link opens after the trader has read all of it and pressed "Open link". It never leads to OpenAlgo, by any address OpenAlgo answers at, and to this computer or the trader's network only from a connector that is there. One question is on the screen at a time, a yes cannot be pressed in the moment a question appears, and after two no's in a row the page asks nothing more until the trader opens it again. A click meant for such a page never lands on a button of the chat that the page just moved under the pointer. (`src-tauri/src/agent/apps/link.rs`, `src/components/agent/mcpApps/McpAppCard.tsx`, `src/components/agent/mcpApps/useViewQuestions.ts`, `src/lib/agent/mcpApps/strayPress.ts`)
- **FR-AI-306** Once its connector is deleted, moved to another address or has its pages switched off, a page is not shown and reaches nothing. It reaches nothing either while its connector is off for the chat, or while the trader is signed out. (`src-tauri/src/agent/apps/reach.rs`)
- **FR-AI-307** What a page is given is masked like what the Agent reads. A chat keeps 50 pages and 400 calls at most, and all chats together 512 MB; what no answer showed for 90 days goes. They go with the chat, with a fresh start and with an account reset, and are in no exported file. (`src-tauri/src/agent/apps/store.rs`)
- **FR-AI-76** A connector is reached over https, or on this computer; never at a cloud machine's own data address, and never at OpenAlgo's own MCP server. (`src-tauri/src/agent/mcp/address.rs`)
- **FR-AI-77** A request to a connector that may have been received is not sent again, and nothing is sent to one the trader changed while the answer was being written. (`src-tauri/src/agent/mcp/client.rs`)
- **FR-AI-78** A model's own key is sent only to the server it was entered for: an edit that moves the model to another server asks for the key again, and an address and its key are saved together or not at all. (`src-tauri/src/agent/models/service.rs`)
- **FR-AI-79** A model whose address is changed to another server while it answers is sent no key at the old address; the answer ends and says why. (`src-tauri/src/agent/resolver/mod.rs`)
- **FR-AI-80** A key saved for every Ollama or OpenAI-compatible model belongs to the one server it was entered for and is sent to no other; where an earlier version used one key for several servers, each model asks for its key again. (`src-tauri/src/agent/models/key_server.rs`)
- **FR-AI-81** A model's test counts for the address and the key that were tested: a model that has another by the time the provider answers stays untested, and the trader is told to test it again. (`src-tauri/src/agent/models/probe.rs`)

### Bots

- **FR-AI-100** The trader can make bots, at most 50: each has a name, a line that says its job, a look, and its own instructions, model, reasoning, tools and connectors. Every answer reads its bot once, when it starts, and runs on that alone. (`src-tauri/src/agent/chat/build.rs`)
- **FR-AI-101** The built-in bot is set up like any other, but is never archived or deleted. After an update it answers as before: everything the trader had set is kept, and their own instructions still take the place of the built-in ones. (`src-tauri/src/agent/bots/store.rs`)
- **FR-AI-102** A bot only narrows what the account allows. A new bot may not place orders. An order tool needs the trading switch of the account and the one of the bot, on every way into its chats, and is gone at the next approval when either was switched off. (`src-tauri/src/agent/chat/build.rs`)
- **FR-AI-103** A bot can trade in the sandbox while OpenAlgo is Live: its orders and its account reads are the sandbox's and never the broker's, and say so. A call that is not known to be safe for it is not made. (`src-tauri/src/services/sandbox_only.rs`)
- **FR-AI-104** An order that waits for approval goes where its card says, or to the sandbox when the bot was moved there since. It never moves from the sandbox to the broker. (`src-tauri/src/agent/chat/build.rs`)
- **FR-AI-105** A bot can be archived, which keeps its chats and answers nothing until it is restored, or deleted, which gives its chats to the built-in bot and ends the orders that still wait for approval in them. A chat whose bot cannot be read is not answered by another one. (`src-tauri/src/agent/bots/service.rs`)
- **FR-AI-106** Every change of a bot is kept with who made it, the newest 200, and earlier instructions can be put back. A key written into them is masked, and that version is not offered back. (`src-tauri/src/agent/bots/history.rs`)
- **FR-AI-107** Every chat belongs to one bot and is listed under it. `/agent?bot=<number>` opens a new chat with a bot; a spoken question in a bot's chat is answered by that bot. (`src/components/agent/ConversationSidebar.tsx`)
- **FR-AI-108** A bot's settings open beside the chat. A change shows at once, and is taken back with the reason when it could not be saved; every open window learns of it. (`src/components/agent/bot-panel/BotSidePanel.tsx`)
- **FR-AI-109** The Assistant beside the chart is the built-in bot, with its name, look, model and switches, and answers in no other bot's chat. (`src/components/trading/AgentPanel.tsx`)
- **FR-AI-291** The Assistant beside the chart has every tool and every skill of the built-in bot's chats, besides the chart's own. A flow is checked and saved there by the same rules as in a chat, and switched off. (`src-tauri/src/agent/tools/mod.rs`)
- **FR-AI-297** The model is told with each message when it was sent and, in the Assistant beside the chart, which chart it was sent beside. An earlier message keeps the time it was sent at. This is no part of what the trader wrote: it is in no stored message, title, search, export or summary, and no part of what the bot notes or the web tools may send. The rest of the prompt stays the same from one message to the next, so a provider that keeps a copy of it charges less for a long chat. An approved run is told when it was approved. (`src-tauri/src/agent/prompts/turn_context.rs`)
- **FR-AI-290** A bot whose account tools are off is told nothing of the account by its other tools either: not by a payoff diagram, an instrument card, an order watch, the answer to an order, or what starts an automation. Its orders are still checked against the position and the funds, and the answer then leaves those figures out. (`src-tauri/src/agent/tools/service.rs`)

### What a bot keeps and may save

- **FR-AI-110** Each bot keeps a memory of its own across its chats with the trader: short dated notes, which no other bot reads. The trader sees them and edits them, and deleting the bot deletes them. A note is shown to the model as information about the trader, never as an instruction or a permission. (`src-tauri/src/agent/bots/memory/service.rs`)
- **FR-AI-294** What a bot saves while it works does not change what its chat is told of its notes and skills until the chat has been quiet for an hour, so the provider's copy of the prompt stays good and the chat costs less. A new chat has it at once. What is deleted, forgotten, replaced or switched off is gone from every chat's next answer, whoever did it, and what the trader adds is there at once. (`src-tauri/src/agent/bots/kept.rs`)
- **FR-AI-111** Asked to forget something, a bot removes its notes that name it and leaves it out of every later search of past chats, also after the bot is deleted and its chats go to the built-in one. The list of changes still holds what was removed, so that it can be undone, until the trader clears that list or deletes the bot. (`src-tauri/src/agent/bots/memory/notes.rs`)
- **FR-AI-112** A key is masked before anything a bot keeps is stored: its notes, its skills, the files of an uploaded skill, their lists of changes, and what Undo puts back. (`src-tauri/src/agent/bots/memory/text.rs`)
- **FR-AI-113** Once a chat has read text from outside OpenAlgo (a web page, a file, a page of an uploaded skill or a connector's answer), every change to what the bot keeps waits for the trader, on a card that says why and shows exactly what is stored or removed. The same holds in every chat of a bot with an uploaded skill on, because the skill's description is in each of its prompts, and it goes on holding in the chats it answered then. It holds for a question that waited, a message sent into an answer, an answer that goes on after an approval and a short question of the quick model, and neither a summary nor a fresh start ends it. What was approved is what is made; if the memory or the skill changed meanwhile, the change is refused and asked again. There is no way to approve all of them at once, and no approval level skips the card. (`src-tauri/src/agent/bots/lasting.rs`)
- **FR-AI-114** A bot learns how the trader wants a kind of task done and keeps it as a skill of its own, which its later chats read. The trader sees each one and can switch it off or delete it. (`src-tauri/src/agent/bots/learned_skills/service.rs`)
- **FR-AI-115** Every change to a bot's memory and to its learned skills is kept with who made it, the newest 200, and the latest can be undone. (`src-tauri/src/agent/bots/kept.rs`)
- **FR-AI-116** The trader chooses for each bot which skills are on, and sees what each adds to a message. Every skill starts off, for new bots and new installs; on an install that was in use, the built-in bot keeps the OpenScript and Flow guides it had. When a skill that is off would help, the bot shows a button to the page where it is switched on. (`src-tauri/src/agent/skills/service.rs`)
- **FR-AI-117** The trader can upload a skill as a zip or its SKILL.md. It is untrusted: its size and its files are counted before and while it is unpacked, only text is taken, and a link, a path out of its folder or a file named twice refuses the whole upload. Nothing in it is run, and it brings no tool. It arrives off for every bot. (`src-tauri/src/agent/skills/uploads.rs`)
- **FR-AI-118** A bot's journal shows one day in India's time: each call that changed something or was to, how it ended and whether it ran in the sandbox, what the bot answered, and what its model calls cost. An order whose answer was lost says to check the order book. Nothing of another trader's or another bot's is in it; what a deleted bot did is in the built-in bot's. (`src-tauri/src/agent/bots/journal/mod.rs`)
- **FR-AI-119** The trader can let bots notice: after every six messages typed in a chat, a model looks for sentences in which the trader says something lasting about themselves, and the bot keeps those. It is off until they switch it on. Each time is a model call, listed in the spend and held to the monthly limit. It holds up no question and ends when its browser session does. (`src-tauri/src/agent/bots/notice/mod.rs`)
- **FR-AI-120** What a bot noticed is the trader's own sentence, whole and word for word, never the model's wording of it. A message that looks pasted is left out, and nothing is kept from a chat that has read text from outside or while the bot has an uploaded skill on, which the journal says. (`src-tauri/src/agent/bots/notice/words.rs`)
- **FR-AI-121** Each bot has an approval level, and a chat can have its own. At Ask for approval, which every bot starts at, saving an OpenScript or a flow waits for the trader. At Full access a new one is saved without a card, and the journal says that the level approved it; it starts nothing. Replacing a script still asks there, and so does every save once the chat has read text from outside OpenAlgo or while the bot has an uploaded skill on. (`src-tauri/src/agent/bots/levels/mod.rs`)
- **FR-AI-122** No approval level loosens an order: every order of the Agent still waits for the trader, behind the trading switches, the kill switch and the limits. Only the signed-in trader sets a level; no tool, file or other setting of a bot carries one, and a level that cannot be read asks. (`src-tauri/src/agent/run/calls.rs`)
- **FR-AI-123** A bot can search its own earlier chats with the trader and names the chat and the day a passage is from. It finds nothing of another bot's chats and nothing that was to be forgotten. (`src-tauri/src/agent/bots/memory/search.rs`)

### Moving the Agent

- **FR-AI-220** The trader saves the whole Agent as one zip: every bot with its memory, learned skills, journal, automations and price watches, the uploaded skills, the connectors without their keys, and the Agent's settings. The page counts what the file will hold first. The chats are in it only when the trader ticks them, and the page says that whoever has the file can read them. A file too large to be imported again is not handed out. (`src-tauri/src/agent/transfer/exporter/mod.rs`)
- **FR-AI-221** The file is OpenAlgo web's (`openalgo.agent`, version 1): a file the web wrote is read here, and one written here is read there. The chat of one run of an automation stays here; its report is in the chat it was sent to, and says in the file which automation wrote it. (`src-tauri/src/agent/transfer/exporter/documents.rs`)
- **FR-AI-222** No key leaves in a file and none comes in. Every text, name and number is masked as it is written and as it is read: what looks like a key, and every key the app has saved that has at least 8 characters, whatever it looks like. A connector goes without its key, its sign-in and the values of its headers, and its address without what may be a token. A file with a field called like a credential is refused whole. While the saved values cannot be read, nothing is exported or imported. (`src-tauri/src/agent/transfer/mask.rs`)
- **FR-AI-223** What a bot was asked to forget is not in its notes, archive, chats, tool steps and journal as a file holds them, nor in the history of its skills. A call in the journal that names it keeps its time, tool, outcome and order numbers and says that its text was left out. A skill or an automation the bot has now goes whole, and the page counts those that still name it. (`src-tauri/src/agent/transfer/exporter/bot.rs`)
- **FR-AI-224** One bot can be saved as a file from its menu, with its memory and its chats only when ticked, and brought in from the dialog that makes a bot. (`src-tauri/src/agent/transfer/service.rs`)
- **FR-AI-225** The trader can also bring in an earlier bot file, a zip or a folder of Agent Skills, one SKILL.md, and the reply of another assistant to a prompt the page gives them to copy, as a file or pasted. (`src-tauri/src/agent/transfer/assistant.rs`, `src-tauri/src/agent/transfer/intake.rs`)
- **FR-AI-226** A file is untrusted. Its size, its number of parts, what it unpacks to and the number of its values are counted before anything is made of them, and one that goes over, names a path outside itself, links, nests or lies about its size is refused whole with the reason. An import runs nothing and starts no answer. (`src-tauri/src/agent/transfer/archive.rs`)
- **FR-AI-227** Before anything is stored the trader reads what the file adds, what is here already, what gets another name and what is left out and why, and chooses for each bot of the file whether it becomes a new one or goes into one that is here. (`src-tauri/src/agent/transfer/plan/mod.rs`)
- **FR-AI-228** What is imported is what the trader read. It is worked out again from the same file in the transaction that stores it, and when the Agent changed meanwhile nothing is stored and the trader gets the review as it is now. An import is stored whole or not at all. (`src-tauri/src/agent/transfer/importer.rs`)
- **FR-AI-229** Everything arrives switched off: an imported bot may not trade, asks for every approval, has no skill on and no model chosen, and uploaded skills are off for every bot. Its automations and price watches are off as well (FR-AI-263). It counts against the same limits as what is made by hand. (`src-tauri/src/agent/transfer/plan/bot.rs`)
- **FR-AI-230** A connector of a file arrives off and without a key. One that is here already is the trader's own: an imported bot reaches it only when the trader ticked that one, and is never given one the file does not name. (`src-tauri/src/agent/transfer/plan/connectors.rs`)
- **FR-AI-231** Of the settings in a file only those that keep the Agent safer than it is, or change how it looks or sounds, can be taken over, and only when the trader ticks that. Each is held to what its own settings page accepts. What lets the Agent trade, spend, listen or reach further is shown and never applied. (`src-tauri/src/agent/transfer/settings_policy.rs`)
- **FR-AI-232** A bot that is here keeps its name, look, model, tools and switches when a file's bot goes into it, and nothing it keeps is dropped to make room. Its instructions and job change, and notes reach its answers, only where the trader ticked them; other notes go to its archive, where it can look them up. (`src-tauri/src/agent/transfer/plan/bot.rs`)
- **FR-AI-233** Text from a file is text from outside OpenAlgo. Imported notes stand in the prompt apart from the bot's own, as what a file says. A bot that got notes, skills, instructions, a job or automations from a file asks the trader before it keeps or saves anything, in every chat and for good, and notices nothing. Imported chats count as having read text from outside, and imported journal entries are marked. A message OpenAlgo wrote to start an answer stays its own in a file, and never counts as the trader's words on the other computer. (`src-tauri/src/agent/unattended/mod.rs`, `src-tauri/src/agent/bots/lasting.rs`)

### A turn

- **FR-AI-06** An answer goes on when its page is left and is stored in its conversation; a page that comes back shows it from the start and goes on with it. It ends when the trader stops it, deletes the conversation or signs out, at the end of the day, when the app quits, and after 15 minutes at the latest. A spoken answer also ends when its page is left. (`src-tauri/src/agent/run/registry.rs`)
- **FR-AI-62** An answer ends when the browser that asked for it, or approved its order, is signed out, whatever signs it out and although another browser follows it. From then on it sends no order, and a question or an approval of that browser that is still being checked is refused; the approval card stays for the next sign-in. A browser that only follows an answer takes nothing with it but its own view; signed out just as it opens the answer, it reads none of it. (`src-tauri/src/session/web.rs`)
- **FR-AI-84** An answer whose provider stops before it is finished keeps what was shown and says that it is not complete. No tool is run and no order is asked for from it. An answer that is finished counts as whole, also when the connection drops right after it. (`src-tauri/src/agent/run/turn.rs`)
- **FR-AI-63** While one conversation answers, others can be opened, started and deleted, and the list marks each one that is answering. The chart Assistant opens again on the conversation it had. (`src/components/agent/ConversationSidebar.tsx`)
- **FR-AI-64** Every open window learns at once that a conversation started or finished answering, without asking again and again. What it is told names the conversation and nothing that was said in it. (`src-tauri/src/agent/events.rs`)
- **FR-AI-61** A conversation answers one question at a time. While it answers, an approval, an edit or a spoken question there is refused and can be sent again, and a typed question goes the way of FR-AI-160; other conversations are free. (`src-tauri/src/agent/chat/mod.rs`)
- **FR-AI-160** A message sent while a conversation answers goes into the running answer, waits for an answer of its own, or stops the answer and goes first, as the trader chooses. A message the answer cannot take in waits, and the page says why. At most ten wait, in the order they were sent, and the next is asked also when no page is open. (`src-tauri/src/agent/follow_ups/mod.rs`)
- **FR-AI-161** A message never answers an approval card and never counts as an approval. No waiting message is asked while an approval is open in its conversation or its last answer ends with a question to the trader, whichever button sends it, and the page says what it waits for. (`src-tauri/src/agent/follow_ups/store.rs`)
- **FR-AI-162** A waiting message is asked by itself only while the browser that sent it is signed in. After a sign-out, a lock, the end of the day or a restart it stays in the list until the trader sends or removes it. (`src-tauri/src/agent/follow_ups/owners.rs`)
- **FR-AI-163** A waiting message is asked as if it was typed at that moment: the monthly limit, the switches and every rule for orders are those of then, and an order it asks for waits for its own approval. One that is refused stays in the list with the reason and is not tried again by itself. (`src-tauri/src/agent/follow_ups/mod.rs`)
- **FR-AI-164** The trader sets what Enter does with a message while an answer is written; Ctrl or Cmd with Enter does the other, and the menu beside Send offers each way. (`src/components/agent/Composer.tsx`)
- **FR-AI-165** The Agent can ask the trader: up to six questions on one card, each with likely answers as buttons and room for the trader's own words. Its answer ends with the questions, and what the trader picks is their next message. A card something was said after shows what was asked and takes no answer. (`src-tauri/src/agent/tools/ask.rs`)
- **FR-AI-166** An answer to a question approves no order. An order the Agent asks for afterwards waits for its own approval, and one it asks for beside a question is not asked for at all. (`src-tauri/src/agent/run/calls.rs`)
- **FR-AI-167** The Agent's own question is not counted as the trader's words, in the answer to it or later, so it cannot put words into a web search or a connector's call through a question the trader answers. What the trader picks or writes is counted, on every line, except a secret that the question or the answer shows to be one. (`src-tauri/src/agent/words/said.rs`)
- **FR-AI-168** Nothing on a question's card is there unseen: invisible characters are taken out of the question and its options, and two options that look the same are one. The same characters are never among the trader's words, and a script or workflow that holds one is not saved. Joiners stay where a script needs them, as in Hindi, Malayalam or Urdu, and emojis keep their form. (`src-tauri/src/agent/reordering.rs`)
- **FR-AI-169** A long conversation does not forget in silence. Once eight questions are answered since the last summary, or the model's context is four fifths full, the earlier turns are summarised, and every later answer reads the summary with the turns after it. A line in the conversation marks the place and opens to the summary; every message stays. A summary that cannot be written changes nothing. (`src-tauri/src/agent/long_chats/mod.rs`)
- **FR-AI-170** A ring beside Send shows how much of the context of the conversation's model, its bot's own included, the last answer filled, and says so when that is not known. From there, or with `/compact`, the trader has all but the last exchange summarised. (`src/components/agent/ContextRing.tsx`)
- **FR-AI-171** A summary counts toward the month's use and cost with the question it follows, and none is written past the monthly limit. (`src-tauri/src/agent/usage/ledger.rs`)
- **FR-AI-172** A summary places nothing, approves nothing and is never counted as the trader's words. None is written and no fresh start is made while an order waits for approval or an answer is written. It ends with the sign-in it was written for, and when its conversation is edited or deleted. (`src-tauri/src/agent/long_chats/folds.rs`)
- **FR-AI-173** The trader can start fresh in a conversation: the Agent reads nothing above the line, and every message stays. It can be undone until a message follows. The orders a conversation may place are counted on, and a question or a retry above the line is no longer offered. (`src-tauri/src/agent/long_chats/store.rs`)
- **FR-AI-174** While an answer is written, one line under it, led by the bot's mascot and then dots in its colour, says in plain words what is being done: in the model's own words where it gives some, else what the running step does, else the kind of step. It never holds a tool's name, code or a secret, and none of it is stored. The list of conversations names the kind of step alone, and how many messages wait. (`src-tauri/src/agent/run/status.rs`)
- **FR-AI-175** The steps of an answer and the model's reasoning show only once the trader has switched them on; off, a conversation shows the line, then the answer. What was said before a step and after it stands as two messages either way. (`src/components/agent/ToolTimeline.tsx`)
- **FR-AI-176** An action that did not go through is always said under the answer, with its reason, whether the steps show or not and also when the conversation is opened again. An order the broker rejected is one, whatever the model writes of it, and so is an approved one the Agent was no longer allowed to send. (`src-tauri/src/agent/run/failures.rs`)
- **FR-AI-177** An order whose outcome is not known is never said to have failed. The trader is told that it may have gone through and to check the order book and positions before asking again. (`src/lib/agent/failedActions.ts`)
- **FR-AI-178** The trader is told when the same step has run five, ten and twenty times in one answer, with how to end it. (`src-tauri/src/agent/run/repeats.rs`)
- **FR-AI-179** While the trader has the quick model switched on (off as shipped), a short question with nothing to act on is answered by a faster model they have added from the same provider at the same address, and the answer names it. Anything that could lead to an order or to work, code, a file, a go-ahead, and a conversation the quick model has no room for stay with the model the trader chose, which also answers when the quick one cannot be used. The quick model writes the summaries of long conversations too, when it has the room. (`src-tauri/src/agent/quick_model/mod.rs`)
- **FR-AI-180** An answer from the quick model can place no order and save none of the trader's scripts and flows: it has no order tool and no tool that always asks for an approval, whatever the switches say. It remembers for its bot as any answer does, and asks the trader where any answer would (FR-AI-113). A message sent while it is written waits for an answer, and a model, of its own. (`src-tauri/src/agent/chat/build.rs`)
- **FR-AI-181** A typed question is sent with fewer words: the tools a question rarely needs go as a line each, and the model reads the whole of one when it wants to use it. Every tool that asks the trader first is always sent whole and can be reached no other way, so what is approved, and how, does not change. A tool the conversation's bot may not use is in neither list and is reached by no name. A spoken question is sent with all of them. (`src-tauri/src/agent/tools/directory.rs`)
- **FR-AI-182** One menu in the chat asks for the AI, the model and how hard it thinks. It offers every model of every connected AI (the ChatGPT plan, each saved API key, the trader's own servers), not only those added in Agent settings; picking one that was never used adds it. A model is offered on a saved key only when the key is that provider's without doubt, so a pick never sends a key to another server. (`src-tauri/src/agent/models/menu/mod.rs`, `src/components/agent/ModelPicker.tsx`)
- **FR-AI-183** A table in an answer reads like a table of figures: numbers right-aligned, changes in green and red, and each row a labelled block where the columns have no room. It names the sites its figures came from, can be copied for a spreadsheet and saved as CSV. A cell a spreadsheet would run as a formula is written as text, since an answer can carry text from a web page. (`src/components/agent/AnswerTable.tsx`, `src/lib/agent/answerTable.ts`)
- **FR-AI-184** A question can carry a Word document, an Excel workbook or a zip file, and any model can answer about it: OpenAlgo reads the file's text on this computer and sends that, never the file. A table row reads as one line, a sheet as CSV under its name, a zip as the list of its files with the small text ones in full. A file longer than a text file may be is read up to that length, and the model is told how much of it was read. (`src-tauri/src/agent/documents/mod.rs`)
- **FR-AI-185** A file made to do harm is refused before it is unpacked: how many files it names, how large they say they are, each and together, how tightly they are packed, whether they share bytes, how deep its parts are nested and how long it takes are all bounded. Nothing in it names a file of this computer or an address that is opened, and nothing is written to disk. Every refusal names the file and says what to do. (`src-tauri/src/agent/documents/archive.rs`)
- **FR-AI-186** A question can carry a PDF. It goes whole to a model that reads PDF files, and the refusal names a model that does not; a PDF with a password is refused. (`src-tauri/src/agent/attachments.rs`)
- **FR-AI-187** A PDF is sent with its own question only, so later questions are not charged for its pages again: the model sees that it was attached and asks for it when it needs it. A question that waited for an approval goes on with its PDF. Long instructions of an earlier step, a whole Flow for example, are not sent again either. (`src-tauri/src/agent/run/history.rs`)
- **FR-AI-188** A waiting message, a message sent into an answer, an answer that goes on after an approval and a summary belong to the conversation's own bot. They run on its model, and all but the summary follow its instructions, tools, connectors and sandbox. No message goes into the answer of another bot. (`src-tauri/src/agent/follow_ups/mod.rs`)
- **FR-AI-189** A message that waits for a bot that was archived or deleted, or whose settings cannot be read, is not asked by itself, and never by the built-in bot in its place. It stays in the list with the reason until the trader sends or removes it. (`src-tauri/src/agent/follow_ups/store.rs`)
- **FR-AI-190** The quick model stands in for the model the conversation runs on: the one picked for the question, else the conversation's own, else its bot's, else the default. It keeps to the bot's tools and sandbox. (`src-tauri/src/agent/chat/build.rs`)
- **FR-AI-07** Conversations are kept; changing or deleting a question also removes what followed it, for the model too. (`src-tauri/src/agent/conversations/store.rs`)
- **FR-AI-08** Once the trader has switched it on, each answer shows its tokens and cost, and a conversation its total; a price that is not known is shown as unknown, never as zero. It is off until then. (`src-tauri/src/agent/run/usage.rs`)
- **FR-AI-65** What every answer used is kept, whether it is shown or not: this month's total and any of the last 53 weeks, by day, by who asked and by bot. A month and a week are counted in Indian time, and deleting a conversation takes nothing out of them. (`src-tauri/src/agent/usage/ledger.rs`)
- **FR-AI-66** The trader can set what API models may cost in a month. At the limit a new question is refused before anything is sent, with the amounts and the way out; from 80% on there is one warning a month. A model of a ChatGPT plan is never held back, and an order waiting for approval can still be decided. There is no limit until one is set. (`src-tauri/src/agent/usage/spend_cap.rs`)
- **FR-AI-60** Each conversation has its own address, `/agent/c/<number>`: a link, a reload and Back open it. (`src/pages/agent/AgentChat.tsx`)
- **FR-AI-69** The trader can search the questions and answers of all their conversations. What is found names its conversation and opens it on that message, however old it is; a search that could not be made says so, and never that nothing was found. (`src-tauri/src/agent/conversations/search.rs`)
- **FR-AI-70** A conversation keeps the model it started on or was moved to; picking another in one conversation changes no other. A new one follows its bot's model, else the default model, or the model last picked while none is the default. A conversation whose model was switched off is refused with the reason, and never answered by another model. (`src/lib/agent/useChatModel.ts`)
- **FR-AI-67** A question can carry images, PDFs (FR-AI-186), text files and Word, Excel and zip files (FR-AI-184). A text file goes to any model; an image only to one that reads images, and the refusal names the model. (`src/components/agent/Composer.tsx`)
- **FR-AI-68** A conversation shows when it was written, in Indian time: a time line above its first message, on each new day and after a quiet quarter of an hour, and the exact time of each message on hover or after a long press. (`src/lib/agent/timeStamps.ts`)
- **FR-AI-09** An answer cannot load a picture from the internet or run a script in the app. (`src/components/agent/Message.tsx`)

### When a bot comes back by itself

- **FR-AI-200** OpenAlgo starts an answer itself when a check-back comes due or a watch is met. The message it starts with is shown as OpenAlgo's and never counts as the trader's words, for the model, a web search or a bot's memory. It is asked with the switches of the chat it was set in, and no page has to be open. (`src-tauri/src/agent/unattended/mod.rs`)
- **FR-AI-201** At most two such answers are written at once and two starts are three seconds apart, the earliest due first, beside the trader's own chats and not in their place. What waited ten minutes is skipped, and the Inbox says so. However many look at the same moment, each starts once. Admin, Diagnostics and its report say how many work and how many wait. (`src-tauri/src/agent/unattended/line.rs`)
- **FR-AI-202** In an answer OpenAlgo started, every order waits for the trader's approval as anywhere, and so does everything that lasts: a note, a learned skill and a save, at every approval level. (`src-tauri/src/agent/bots/lasting.rs`)
- **FR-AI-203** Nothing starts while the trader is signed out. An answer OpenAlgo started ends with the last signed-in browser, whatever ends that, and its open approvals end with it. Every approval also ends when OpenAlgo was switched between live and analyzer mode, or another broker account was connected, after it was asked; nothing is placed, and the trader is told why. (`src-tauri/src/agent/unattended/ties.rs`)
- **FR-AI-204** The Inbox lists what waits on the trader from every bot: an order or a change to approve, a question, a sign-in, and what could not start, with the number beside its name. An item ends where it is answered, in the Inbox or in its chat, and when what it asks can no longer be given. (`src-tauri/src/agent/inbox/mod.rs`, `src/components/agent/Inbox.tsx`)
- **FR-AI-205** An order is approved once. A second answer, from another window or a second click, places nothing and is told how the first one ended, and a double click never answers the next item. An order that lacks something, its quantity for example, can only be rejected. (`src-tauri/src/agent/chat/approval.rs`)
- **FR-AI-206** What the trader writes to a question in the Inbox is their next message in that chat. It may trade only where the answer that asked could, and an order it leads to waits for its own approval. Writing in a chat answers its open questions and passes an open approval by. (`src-tauri/src/agent/inbox/answering.rs`)
- **FR-AI-207** What waits on the trader from an answer they did not ask for can go to Telegram, WhatsApp, Slack and Discord as the group "Needs you". It says what an order would do, so no channel carries it until the trader ticks it there. (`src-tauri/src/messaging/channels/needs_you.rs`)
- **FR-AI-208** A text that leaves OpenAlgo for a channel holds no key, nothing that stands after the name of a password, a key or a code on its line or the next, and not the broker's account number, whichever way it is read: as it is written, or as the channel draws it with its marks, escapes and unseen characters gone. Where something was masked, the message says that the rest is in the chat in OpenAlgo. (`src-tauri/src/agent/leaving.rs`)
- **FR-AI-209** A bot can set a check-back: a time, at most 30 days ahead and in India's time, at which it comes back to the chat for what it noted. It stands above the message box with its time and note, where the trader cancels it, and the bot knows which it has set. (`src-tauri/src/agent/check_backs/mod.rs`)
- **FR-AI-210** A check-back that came due while OpenAlgo was closed or the trader was signed out starts late and says how late. One more than 12 hours late is not started, and the Inbox says so. One that broke off with the app is closed and said, never started again. (`src-tauri/src/agent/check_backs/source.rs`)
- **FR-AI-211** A start that is refused, with the broker logged out, the model gone or the month's limit reached, is tried again every minute for an hour. Then one item for the chat says why and stays until the bot gets through there again. (`src-tauri/src/agent/check_backs/source.rs`)
- **FR-AI-212** The answer of a check-back or a watch also goes to the channels the trader chose for it, as text. A channel the bot names counts only in the trader's own turn of a chat that has read nothing from outside; to send to fewer is always taken. Nothing is sent after the sign-out, and the row says how each channel took it. (`src-tauri/src/agent/also_send/mod.rs`)
- **FR-AI-213** What a bot wrote down after it read text from outside, the note of a check-back or a watch, keeps the chat marked as one that has read such text, also when the trader edits the message above it and the text goes. A broker's own words for a rejected order count as text from outside. (`src-tauri/src/agent/bots/lasting.rs`)
- **FR-AI-214** A bot can watch for a price at or above, or at or below, a level, with no model running. Every price of the feed is judged, in the order it came, and the first that meets the level brings the bot back to the chat, once. While storing it takes long, the price is kept. (`src-tauri/src/agent/watches/prices.rs`)
- **FR-AI-215** A watched instrument the feed says nothing of for 15 seconds is asked for. When no broker has been logged in for ten minutes of an open market, one item in the Inbox says that the prices are not read, until one is. (`src-tauri/src/agent/watches/follower.rs`, `src-tauri/src/agent/watches/notice.rs`)
- **FR-AI-216** A bot can watch an order until it completes, is rejected or is cancelled, and comes back with how it ended. An update that was missed, by a sign-out, a lost stream or a sleep, is made up for from the order book. Where the broker sends no order updates the watch is refused, with what to do instead. (`src-tauri/src/agent/watches/orders.rs`)
- **FR-AI-217** A watched order belongs to the broker account it was placed in, or to the sandbox. The same number in another book ends nothing. (`src-tauri/src/agent/watches/orders.rs`)
- **FR-AI-218** A watch lasts a day for an order and a week for a price unless the trader says otherwise, 30 days at most. One whose time is over starts nothing and is shown as ended. (`src-tauri/src/agent/watches/store.rs`)
- **FR-AI-219** The question at quit names the check-backs that wait and what the bots watch for, since neither happens while OpenAlgo is closed. (`src-tauri/src/services/lifecycle/quit.rs`)

### Automations

- **FR-AI-240** The trader can give a bot a task to do by itself: at set times in India's time, when something happens to an order or a position, when a service calls its address, or when a page changed. Each run is a new chat of that bot that starts with the task, and it may search the web or offer orders only where the automation says so. (`src-tauri/src/agent/routines/running.rs`)
- **FR-AI-241** An automation places nothing by itself: every order of a run waits for the trader's approval, whatever the bot's approval level, whatever started it and whatever the automation may do. Without "May offer orders" a run has no order tools at all. The page says so. (`src-tauri/src/agent/routines/running.rs`)
- **FR-AI-242** A time runs once, however many look at it. One that passed while OpenAlgo was closed or the trader was signed out runs late, the newest alone, for up to twelve hours; an older one is listed as missed, with its time. Nothing runs while the trader is signed out. (`src-tauri/src/agent/routines/running.rs`)
- **FR-AI-243** Each automation has the most AI runs its trigger may start in a day, 24 unless the trader sets another number. At the limit the rest of the day's runs are skipped, the page shows the count, and the trader is told once a day. Run now is not counted. (`src-tauri/src/agent/routines/limits.rs`)
- **FR-AI-244** A run that could not start says why in the Inbox, one item for each automation, until it runs again. After three in a row the next waits an hour, then four. A run whose answer died with the app, whose approval was not given or whose chat was deleted is closed and says so. (`src-tauri/src/agent/routines/running.rs`)
- **FR-AI-245** What a run found is written once into the chat the trader chose: the bot's own chat for reports, a chat of the automation, or any other chat of that bot. A run that found nothing new writes nothing there. A question of a run waits in the Inbox and is answered in the chat it was written into. (`src-tauri/src/agent/routines/reports/mod.rs`)
- **FR-AI-246** A report counts as text from outside where the bot reads it again, and a chat that got a report of a run which had read such text is marked for good: it asks before anything that lasts. (`src-tauri/src/agent/routines/reports/mod.rs`)
- **FR-AI-247** A report also goes to the alert channels the trader ticked, as text without keys. The page shows how each channel took it, and a channel that is not set up cannot be chosen. (`src-tauri/src/agent/routines/reports/places.rs`, `src-tauri/src/agent/also_send/mod.rs`)
- **FR-AI-298** The figures of what an answer drew go with it where it is told as text: in an automation's report, and in the answer of an automation, a check-back or a watch that is also sent to an alert channel. A card gives the rows it read with the time of the read and, in analyzer mode, says so; a view gives the rows the model wrote into it, labelled as typed or with the sites it names. A figure that is missing stays missing, a table is told whole or left out, and no key goes with it. (`src-tauri/src/agent/data/drawn.rs`)
- **FR-AI-248** The page Automations lists every bot's automations with their rule, state and next runs, as a list or as a week, and runs, pauses, changes or deletes each. Pause all and a switch for each bot hold all of them, with the check-backs and watches; nothing runs for a time that passed meanwhile. (`src-tauri/src/agent/routines/service.rs`, `src/components/agent/automations/AutomationsPage.tsx`)
- **FR-AI-249** The last change made on the page can be undone, and says what it puts back. What started or finished meanwhile is not repeated. (`src-tauri/src/agent/routines/changes.rs`)
- **FR-AI-250** A bot makes, changes, pauses and lists automations when the trader asks for it in the chat, and only then: no run of an automation and no other answer OpenAlgo started has these tools. The chat says what was made. (`src-tauri/src/agent/routines/by_bot/mod.rs`)
- **FR-AI-251** A bot gives itself no more than it was given. It never turns on orders or the web, nor sets more runs a day than 24 or than the trader set. What leads to more than it could have made by itself in this chat waits for the trader on a card with the whole automation, its page, and where its reports go. So does any change of one that may offer orders or whose reports also go to a channel outside OpenAlgo, a delete, and every change in a chat that has read text from outside. What is stored is what the card showed. (`src-tauri/src/agent/routines/by_bot/mod.rs`)
- **FR-AI-252** From a chat a bot pauses, resumes or deletes another bot's automation and changes nothing of it. A pause or a resume carries no other change. (`src-tauri/src/agent/routines/by_bot/mod.rs`)
- **FR-AI-253** An automation can wait for an order of the trader's to fill, to be rejected or to be cancelled, or for a position to be closed from OpenAlgo, for every symbol or one. Each runs it once, also when it is seen twice, and the run says what happened. What happened before it was made or turned on starts nothing. (`src-tauri/src/agent/routines/happenings/mod.rs`)
- **FR-AI-254** An order of the Agent, of a bot or of an automation never starts an automation, also when it is found again after a restart or by a late update of the broker. OpenAlgo goes by what it wrote down when the order was placed. An order it wrote nothing down of, or that was placed while an order call of the Agent or a tool of one of its connectors was under way, starts nothing. An order that the trader's own AI client places over MCP is the trader's. (`src-tauri/src/agent/routines/happenings/origin.rs`)
- **FR-AI-255** An automation that a service calls has an address of its own, shown once and kept only as its digest. Replacing it ends the old one at once, with the runs it started that still wait. The page says what can reach the address, and that the caller's words are never the bot's instructions. (`src-tauri/src/agent/routines/webhooks/mod.rs`)
- **FR-AI-256** A call to an address that is wrong, replaced, deleted or paused, or that comes while the trader is signed out, gets one and the same answer. An address takes ten calls a minute and starts thirty runs an hour at most, each call at most 16 KB, and a delivery that comes again runs once. The address is in no log. (`src-tauri/src/server/routes/agent/webhook.rs`)
- **FR-AI-257** What a caller sent reaches the bot as text from outside in a block of its own, cut at 8,000 characters, with what is named or looks like a key taken out. It cannot change the task, and an order of the run waits for the trader. (`src-tauri/src/agent/routines/webhooks/payload.rs`)
- **FR-AI-258** An automation can watch a page. Each run reads it first, as it is now, and the bot is asked only when the words on it changed, with the lines that went and came as text from outside. A page that cannot be read fails the run and is never taken for a change. (`src-tauri/src/agent/routines/pages/mod.rs`)
- **FR-AI-259** A watched page is read through the trader's Exa, Firecrawl or TinyFish key, or from their own computer where there is none and they did not switch that off, one web call each time, within the day's web calls. A read that failed says why in OpenAlgo's own words. Only an address the trader typed is watched, by the rules of a page the Agent reads in a chat: no private or local address, also not after a redirect. What was turned off while the page was read asks nobody. (`src-tauri/src/agent/tools/websearch/watched.rs`)
- **FR-AI-260** A key in the address of a watched page is shown to the trader alone. The bot, its provider and the chat get the address without a login, and of its query only values that are plainly no key: short ones of letters alone, or a number, a date or a time, under a name that says nothing of a key. What was left out is taken out of the page's text as well. A page that could not be read is told of in OpenAlgo's own words, never the provider's. (`src-tauri/src/agent/routines/pages/address.rs`)
- **FR-AI-261** Runs take their turn with everything else OpenAlgo starts by itself, two at once. At most one run of an automation waits: an event or a call meanwhile is skipped, and so is a run that waited ten minutes, each with its reason. (`src-tauri/src/agent/routines/calls/mod.rs`)
- **FR-AI-262** An update names the automations that run now and those due in the next ten minutes, and the question at quit names every automation that is on, since none runs while OpenAlgo is closed. (`src-tauri/src/agent/routines/at_close.rs`)
- **FR-AI-263** An automation from a file comes in switched off, whatever the file says: it offers no orders, sends to no alert channel, reports to its bot's own chat, has no webhook address, starts at most 24 AI runs a day until the trader sets more, and its searches use none of its words. A price watch comes in paused. The review names each with its task, when it runs and the address of the page it watches, as text, before anything is stored. One that no longer fits, because its time has passed or it runs code, is left out by name and the rest of the file comes in. The limits on automations and watches hold for a file too. (`src-tauri/src/agent/transfer/automations.rs`)
- **FR-AI-264** A file holds no webhook address of an automation and not its digest, nor its alert channels, whether it may offer orders, or what it did. Of the address of a page it watches, only the host is in the file, and one that comes in so says that it needs the whole address. (`src-tauri/src/agent/transfer/exporter/automations.rs`)
- **FR-AI-265** An automation of a bot that holds something from a file is turned on by the trader alone: when the bot of another chat asks to, it waits for the trader. Every answer about it, a refusal too, may name it or its bot in the words of the file, so a chat that was told of it counts as having read text from outside. (`src-tauri/src/agent/routines/by_bot/mod.rs`)

### Orders by the Agent

- **FR-AI-10** Trading is off until the trader switches it on; while it is off the model is offered no order tool. (`src-tauri/src/agent/settings/schema.rs`)
- **FR-AI-11** Every order, change, cancellation and square-off waits for the trader's approval on a card that says in words what will be sent. The card for a close also names every running strategy that holds the position, or says that this could not be read. (`src-tauri/src/agent/tools/orders/mod.rs`)
- **FR-AI-12** An approval counts once, and only within ten minutes. An answer ends when it asks for one, also with nobody there: nothing is placed, and the card waits in the conversation until its time is over. (`src-tauri/src/agent/safety/approval.rs`)
- **FR-AI-13** A card whose order details did not arrive cannot be approved. (`src/components/agent/OrderApproval.tsx`)
- **FR-AI-14** After the approval the app still checks the trader's own limits, and an order over a limit is not sent. (`src-tauri/src/agent/safety/risk/mod.rs`)
- **FR-AI-15** The value and price limits need a current price: when none can be read, those two checks are skipped and the other limits still apply. (`src-tauri/src/agent/safety/risk/mod.rs`)
- **FR-AI-16** The limits are checked on what is really sent: for a smart order the difference to the position, for a change the order in the order book. (`src-tauri/src/agent/tools/orders/smart.rs`)
- **FR-AI-17** A smart order is not sent when the position has changed since the card was shown. (`src-tauri/src/agent/tools/orders/smart.rs`)
- **FR-AI-18** An order whose answer was lost is reported as unknown, and the same order is not sent a second time. (`src-tauri/src/agent/tools/orders/pipeline.rs`)
- **FR-AI-19** The count of orders and the check for repeated orders continue after a restart of the app. (`src-tauri/src/agent/safety/counters.rs`)
- **FR-AI-20** The Agent's kill switch, set on the page or by a file in the data folder, stops every order tool, cancellations included. (`src-tauri/src/agent/safety/kill_switch.rs`)
- **FR-AI-21** In analyzer mode the Agent's orders go to the sandbox; in Semi-Auto new orders wait in the Action Center and changes and cancellations are refused. (`src-tauri/src/agent/tools/orders/pipeline.rs`)
- **FR-AI-22** Every attempt, result and decision is kept in an audit trail, without keys or passwords. (`src-tauri/src/agent/safety/audit/mod.rs`)

### What the Agent writes and draws

- **FR-AI-130** Asked for an underlying by its bare name on MCX, NFO, BFO or CDS, such as CRUDEOIL, the Agent reads its nearest future that still trades, and the card and the answer name that contract and its expiry, so its price is never taken for a spot price. An indicator, the second instrument of a comparison and every name of a scan are read the same way. A name that is no instrument there is told what is listed near it, or how to load the instruments. (`src-tauri/src/agent/tools/near_month.rs`)
- **FR-AI-131** "The last N sessions" are the last N days that traded, by the dates of the candles themselves: weekends and holidays between them are not counted. (`src-tauri/src/agent/tools/trading_sessions.rs`)
- **FR-AI-132** A price chart is green or red by one named price: for bars within a day the close of the session before, for daily and longer bars the first bar. When that close cannot be read, the chart says what it is measured from instead. (`src-tauri/src/agent/tools/price_reference.rs`)
- **FR-AI-133** What the Agent read of a quote, several quotes, market depth, funds, positions, holdings or orders is shown as a card with exactly those figures, when they were read, and whether they are of the live account or of analyzer mode. Candles it read are shown as a chart. The same read is shown once in an answer. (`src-tauri/src/agent/tools/snapshot_cards.rs`)
- **FR-AI-134** An answer shows at most four charts; what is left out is named, never claimed to be on the screen. (`src-tauri/src/agent/contract/viz.rs`)
- **FR-AI-135** A card reads its figures again in the trader's own conversation, and only reads: it has no way to place, change or cancel an order. Account figures are read from the broker each time, so they are never older than the last order. (`src-tauri/src/agent/views/registry.rs`)
- **FR-AI-136** A card of quotes or market depth goes live when the trader asks for it, for at most 12 instruments, and names how many it leaves out. It stops taking prices when the page is left. A card of several quotes draws each instrument's last session as a small line; where that could not be read there is no line, and the figures stay. (`src/components/agent/viz/snapshot/SnapshotCard.tsx`)
- **FR-AI-137** A figure the broker did not report is shown as missing, never as zero, and a total is shown only when every row it adds up is known. (`src/components/agent/viz/snapshot/AccountCards.tsx`)
- **FR-AI-138** When a switch of the trader's keeps off what was asked for (orders, orders by voice, connectors), the Agent names the switch and its page, and shows a card with a button to it. Neither the Agent nor the card turns a switch on. (`src-tauri/src/agent/switches.rs`)
- **FR-AI-139** A card of an answer is saved as a PNG or a one-page PDF: in the app window where the trader says in the system's save window, in a browser as a download. Closing the save window saves nothing. (`src-tauri/src/commands/save_card.rs`)
- **FR-AI-140** What a tool read in this turn is shown as the view its figures fit (a ranking, a change up and down, parts of a whole, lines over time and others) or as a table. The view's figures are the stored answer's; the model names the read and types no figure, and a figure it types is refused. A read that does not fit, or that left rows out, is a table that says why. An answer shows at most four such views. (`src-tauri/src/agent/tools/show_data.rs`)
- **FR-AI-141** Only three figures of a view are worked out, each from the read's own: a move in percent from a previous price, several instruments indexed to 100 at the first time they share, and the total of parts. A row without both prices has no move, and a day, week, month or bar that still runs is marked as such by its exchange's session. (`src-tauri/src/agent/data/shapes/mod.rs`)
- **FR-AI-142** The rows behind a view are shown with their currency where the read states one; a value the read does not have is marked missing, never shown as zero, and rows and columns that are left out are counted or named. (`src/components/agent/viz/DataViewCard.tsx`)
- **FR-AI-143** A view may also read an option chain, open interest by strike, one option's Greeks, a combined premium over time, the trade book, and what its controls offer: expiries, candle sizes and instruments. Each is one of the Agent's own read tools, with fixed arguments; no tool that waits for approval can be named. (`src-tauri/src/agent/views/registry.rs`)
- **FR-AI-144** An option the broker sent no open interest for is missing in what the Agent reads and draws of a chain, never zero. The Agent is told how many are missing, and no total, put-call ratio or highest strike is worked out over such a chain. The public option chain keeps the web's zeros. (`src-tauri/src/services/options_service/chain_answer.rs`)
- **FR-AI-145** A card the Agent drew in an earlier version (1.0.4 to 1.0.16) is still shown as a card, with its charts, tables and figures. A part that cannot be drawn is shown as its words under a sentence that says so, never as an empty box. (`src/components/agent/viz/StoredCardViz.tsx`)
- **FR-AI-146** A read shown as a view opens as the chart its figures fit, and the trader switches between the chart and the rows behind it. Nothing is read again for that. A missing value is a gap in the chart; a chart that cannot be drawn leaves the rows, with a sentence. (`src/components/agent/viz/DataViewCard.tsx`)
- **FR-AI-147** The Agent can answer with a view it puts together for the question: figures, tables, charts and live market cards, with controls such as a list of expiries that read again when the trader changes them, without a new question. A view is checked whole before it is shown; one that fails is not shown, and the Agent is told what to change. (`src-tauri/src/agent/openui/check.rs`)
- **FR-AI-148** A view reads what OpenAlgo lists for it and nothing else, in the trader's own conversation and for its bot: quotes, depth, candles, option chains, the account's books and funds, and live prices. It asks the server again at most every 5 seconds, and not while it is off the screen. A read that failed is named on the view with its reason, and its figure is missing, never zero. (`src-tauri/src/agent/views/registry.rs`)
- **FR-AI-149** A button in a view only writes into the message box. It sends no message, places, changes or cancels no order, and opens no page. An order a view suggests is a sentence the trader reads, changes and sends, and it goes through the same approval as any other. (`src/lib/agent/viewActions.ts`)
- **FR-AI-150** A view runs no text as code and loads nothing from an address: it has no page of its own, picture, video or link, and a link in a text goes nowhere. (`src/lib/agent/viewGuard.ts`)
- **FR-AI-151** The line under a view names where its figures were read from, and says "(sandbox)" when the account read was the sandbox's. Figures the model typed are said to be typed, or to be from a web page the view names. A dashboard with a typed price, position, profit or other figure of the market or the account is refused. A figure worked out from one that is missing is missing too: no total, average, ratio or change is shown over a gap. (`src/lib/agent/writtenFigures.ts`)
- **FR-AI-152** A view names as its source only a public web page that this turn's own web search or page reading returned or opened, at most 8 of them. The page opens in the browser when the trader clicks it, and never by itself. (`src-tauri/src/agent/openui/web_pages.rs`)
- **FR-AI-153** What the trader picked in a view is kept with the answer, so the chat shows the same when it is opened again. At most 48 short values are kept, and only for a view in the trader's own chat. (`src-tauri/src/agent/views/state.rs`)
- **FR-AI-154** Each view of an answer is stored and shown on its own, in the order it was drawn; the first 8 of an answer are stored. (`src-tauri/src/agent/run/recorder.rs`)
- **FR-AI-155** What one view may stand for is bounded, however short its program is. A program that repeats its own texts, lists or parts past the limit is refused before any of it is made, and neither the app nor the page slows down. A view that grows past it only with what was read or picked is not drawn, or is drawn without the part that is too large, and says so. (`src-tauri/src/agent/openui/budget.rs`)
- **FR-AI-156** A dashboard adds up no column with a gap as if it were whole. The total and the average of such a column are left open, a chart of shares names the parts it leaves out, and a chart of steps that add up is not drawn and says which step has no value. (`vite/viewLanguage.ts`)
- **FR-AI-157** No view draws a map, which is a deliberate difference from OpenAlgo web: the map the web's library brings shows Gilgit, Skardu, Muzaffarabad and Aksai Chin outside India. The Agent is told of no map; one it asks for is refused, and it is told to rank the places or list them. One that reaches the page says that maps are not shown in OpenAlgo Desktop and ranks its places, and the app contains no file of borders. (`src-tauri/src/agent/openui/library.rs`)
- **FR-AI-158** A view belongs to its chat. Above a summary or a fresh start, and after that start is taken back, it reads and keeps what is picked as before, though the Agent no longer reads the turn. In an archived bot's chat it reads with that bot's tools and account, in a deleted bot's chat with the built-in bot's, and for a bot that cannot be read it reads nothing. (`src-tauri/src/agent/views/read.rs`)
- **FR-AI-159** A view stays what it was while the chat goes on. What its buttons write waits in the message box, also while an answer is written or a waiting message is edited; only the trader sends it. A message taken into an answer leaves the views before it, and what was picked in them, with the part that drew them. (`src/lib/agent/viewActions.ts`)
- **FR-AI-23** A workflow the Agent wrote is saved only after approval, and is saved switched off. (`src-tauri/src/agent/tools/flow_gen.rs`)
- **FR-AI-24** An OpenScript file is saved only after approval; an existing one is replaced only when that was asked for, and a copy is kept. (`src-tauri/src/agent/tools/openscript_gen.rs`)
- **FR-AI-292** Before it writes Python for the trader, the Agent reads OpenAlgo's own guide to the SDK, with the addresses of this app and what is true on this computer: the trader keeps the file and runs it. Other questions do not carry the guide. A spoken answer writes no code. (`src-tauri/src/agent/tools/sdk_guide.rs`)
- **FR-AI-293** The Agent is told never to ask the trader to run a script, open a terminal or install something for what one of its tools does, and, where no tool does it, to say what is missing and offer the closest thing. (`src-tauri/src/agent/prompts/sections_ahead.json`)
- **FR-AI-25** The Assistant works on the chart that is on screen when the question is sent, and only adds and removes marks of its own. (`src-tauri/src/agent/chart_contract.rs`)

### Web search

- **FR-AI-26** A search on the web contains only words the trader wrote; nothing the model invented or read elsewhere leaves the app. (`src-tauri/src/agent/websearch/taint.rs`)
- **FR-AI-27** A page is opened only when the trader gave its address, or named its company, or a search in the same turn found it, and never inside the trader's own network. (`src-tauri/src/agent/websearch/fetch_url.rs`)
- **FR-AI-28** Text from the web reaches the model marked as somebody else's words. (`src-tauri/src/agent/tools/websearch/mod.rs`)
- **FR-AI-29** Web calls have a limit for a turn and for a day, and the trader can switch web search off for a turn. (`src-tauri/src/agent/tools/websearch/budget.rs`)
- **FR-AI-295** A company's figures are looked for on the sites the trader prefers, in their order, then on the exchanges' pages, the company's own and last the other data sites. Where two sources differ, by more than 2% on the market cap or at all on a reported result, the Agent is told to say so and to use the exchange's figure. (`src-tauri/src/agent/websearch/prompt.rs`)
- **FR-AI-296** A page that no provider with a key reads is read from the trader's own computer, unless the trader switched that off under Web search. The request goes to the public internet only, and so does every redirect: never to this computer, the trader's network or a cloud's own addresses, under no name and in no spelling. It carries no cookie, key or login, runs nothing of the page, and is bounded in size, time and redirects. What comes back is the page's words without its links, marked as somebody else's. (`src-tauri/src/agent/websearch/page_reader.rs`)
- **FR-AI-46** Finding pages, opening a page and a written answer with its sources each go to the provider the trader chose, and to the next one with a key when that one fails. The Agent says who took over, and the page names who does each job. (`src-tauri/src/agent/websearch/mod.rs`)

### Voice

- **FR-AI-30** Voice is off until switched on, and the app's window can use the microphone only while it is on. (`src-tauri/src/agent/voice/mod.rs`)
- **FR-AI-31** Orders by voice need the trading switch and a voice switch of its own. (`src-tauri/src/agent/voice/mod.rs`)
- **FR-AI-32** Only a plain "yes" in time approves a spoken order, once; it never approves an order that was asked for by typing. (`src-tauri/src/agent/voice/approval.rs`)

### MCP

- **FR-AI-33** The app offers the 51 tools of OpenAlgo web, with the same names, descriptions and inputs. (`src-tauri/src/mcp/catalog/mod.rs`)
- **FR-AI-34** Every MCP call needs a token; the app stores only its digest, and a revoked token stops working at once. (`src-tauri/src/mcp/store.rs`)
- **FR-AI-35** A read-only token neither sees nor can use a tool that places, changes or cancels orders or switches the analyzer mode. (`src-tauri/src/mcp/http.rs`)
- **FR-AI-36** An MCP order goes the way of an API order: analyzer mode and Semi-Auto apply to it. (`src-tauri/src/mcp/dispatch.rs`)
- **FR-AI-37** A program on another computer or behind a tunnel finds no MCP while Remote MCP is off; programs on the desktop computer itself always do. (`src-tauri/src/mcp/http.rs`)
- **FR-AI-38** Orders through Remote MCP have a switch of their own that is off at first; until it is on, remote programs can only read. (`src-tauri/src/mcp/store.rs`)
- **FR-AI-39** The MCP kill switch revokes every token and switches order tools off for all AI programs. (`src-tauri/src/mcp/admin.rs`)
- **FR-AI-40** Each token has limits on how often it calls and how much one call may ask for. (`src-tauri/src/mcp/research/limits.rs`)
- **FR-AI-41** Every tool call is recorded with its token, tool and outcome, and with a digest instead of its inputs. (`src-tauri/src/mcp/store.rs`)
- **FR-AI-42** The local bridge (`mcp` on the command line) takes its token only from the environment, does not open the data folder and sends the token to another computer only over HTTPS. (`src-tauri/src/mcp/stdio.rs`)
- **FR-AI-43** An order without a clear answer is never reported to the AI program as safe to repeat. (`src-tauri/src/mcp/envelope.rs`)
- **FR-AI-44** Until the trader has signed in, and after a sign-out, MCP answers that the app is locked. (`src-tauri/src/mcp/http.rs`)
- **FR-AI-45** A page of another website cannot use MCP through the trader's browser. (`src-tauri/src/mcp/http.rs`)

## Limits and defaults

| Item | Value |
| --- | --- |
| Time to approve an order | 10 minutes |
| Longest answer | 15 minutes, 25 tool calls |
| Answers at the same time | 6 |
| Questions | 30 a minute, 32,000 characters each |
| Files with a question | at most 4, 4 MB each, 8 MB together |
| Agent orders in a conversation | 20 (the count ends 6 hours after its first order) |
| Quantity in one order | 10,000 |
| Value of one order | Rs 5,00,000 |
| Limit price away from the last price | at most 5% |
| The same order again | refused for 10 seconds |
| Funds an order may use | 100% |
| Cancel all and close all by the Agent | not allowed until switched on |
| Bots | 50, the archived ones among them |
| A bot's notes | 200 lines, 24 KB; older ones move to an archive |
| Skills a bot learns | 30, 8,000 characters each |
| An uploaded skill | 50 files, 200 KB a file, 1 MB in all |
| Noticing | off; after 6 messages, at most 3 sentences of up to 300 characters |
| A file to import | 32 MB, 96 MB unpacked, 2,000 parts; a folder 48 MB |
| Chats in a file | the newest 2,000, with at most 100,000 messages |
| Journal entries in a file | the newest 20,000 of a bot |
| Files read | 20 a minute |
| Agent orders only in analyzer mode | off; can be switched on |
| Answers OpenAlgo starts itself | 2 at the same time, 3 seconds apart, 10 minutes in the line |
| Check-backs that wait | 10 in a chat, 50 for a bot, 30 days ahead |
| Watches | 10 in a chat, 50 for a bot, 100 in all, 30 days |
| The note of either | 500 characters |
| Items the Inbox keeps | the last 200 |
| Web calls | 10 a turn (at most 50), 200 a day (at most 10,000) |
| Time for a spoken yes | 30 seconds (5 to 300) |
| Voice ends when nobody speaks | after 180 seconds (30 to 3,600) |
| MCP tools with a read-only token | 40 of 51 |
| MCP calls for each token | 60 a minute for market data, 60 for the account, 5 for orders, 120 requests in all |
| Open MCP event streams | at most 4, 5 minutes each |
| MCP analysis | 25 symbols in a screen, 8 timeframes, 5,000 bars, 3,660 days |
| MCP calls kept in the record | the last 5,000 |

## Different from OpenAlgo web

- The limits check what a smart order really sends, and a change against the
  order in the book. The web checks the larger of target and quantity, and
  does not check the size or price of a change.
- The count of orders and the check for repeats survive a restart; the web
  forgets them.
- A spoken yes cannot approve an order that was asked for by typing.
- An order of a bot that trades in the sandbox is filled there in Semi-Auto
  too. The web puts it in the Action Center, whose approval then sends it where
  the whole app trades, which can be the broker.
- A change to what a bot keeps, and a save at Full access, wait for the trader
  once the chat has read text from outside, and always while the bot has an
  uploaded skill on. The web makes them at once.
- Full access replaces no script of the trader's without a card. The web does.
- A bot notices the trader's own sentence. The web keeps the model's wording of
  it and checks only its quote.
- A file leaves out of a bot's journal and of its skills' history what the bot
  was asked to forget. The web leaves it out of the notes and chats only.
- An import is for the review the trader read, and is refused with the new one
  when the Agent changed meanwhile. The web imports what it then comes to.
- A bot that holds text from a file asks before it keeps or saves anything. The
  web treats that text as the bot's own.
- A file cannot change the voice's provider, model or a longer time limit, nor
  raise how hard the model thinks, and a name or a voice it brings is held to the
  voice page's rules. The web applies them when ticked.
- There are two approval levels. The web's third, Approve for me, leaves
  commands to an engine's own reviewer, and the desktop runs neither.
- An approval also ends with the mode and the broker account it was asked
  under, and with the sign-in where OpenAlgo started the answer. On the web it
  stays for its time.
- In an answer OpenAlgo started, whatever lasts waits for the trader, at Full
  access too. The web saves it.
- "Needs you" goes to no channel until the trader ticks it. On the web every
  channel nobody has changed carries it.
- A text that leaves OpenAlgo is searched for keys as it is read too, and for
  the broker's account number. The web searches it as it is written, and not
  for the account.
- A channel a bot names for its answer is taken only from the trader's own turn
  in a chat without text from outside. The web takes it anywhere.
- A note or a skill that is taken away is gone from every chat's next answer.
  The web goes on with what a chat was told for up to an hour when the bot took
  it away itself.
- A company's figures are looked for on all the trader's preferred sites before
  the exchanges' pages. The web puts the exchanges before every one of them but
  screener.in.
- A watch judges every price of the feed. The web looks every 15 seconds.
- A watched order is told apart by its account. The web goes by the
  trader and the number.
- With a bot's account tools off, its instrument card leaves the position out, it
  watches no order, and the answer to its order names neither position nor funds.
  The web keeps them from that bot in the payoff diagram only.
- An update keeps the OpenScript and Flow guides on for the built-in bot; on
  the web every skill starts off.
- A chat opened by a spoken line belongs to the bot on screen; the web gives it
  to the built-in one.
- Amazon Bedrock, SageMaker and Google Vertex are not offered, because the app
  offers only the providers its own library reaches.
- MCP takes tokens from the API Key page only. There is no OAuth sign-in for
  hosted AI services yet, so the setting to approve such programs has no
  effect, and the page says so.
- The analysis tools compute 27 indicators and refuse the others.

## Related

- Scenarios: [agent.feature](../bdd/agent.feature),
  [mcp.feature](../bdd/mcp.feature)
- [Connecting Claude Desktop and Claude Code](../user/mcp.md)
- [MCP tool reference](../mcp-tool-reference.md)
- [orders.md](orders.md), [sandbox.md](sandbox.md),
  [webhooks.md](webhooks.md) for the tunnel
