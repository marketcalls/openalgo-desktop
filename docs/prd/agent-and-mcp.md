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
- **FR-AI-75** A connector's tool that is named for an order or for moving money is never offered, and one that may change something is shown but not used. (`src-tauri/src/agent/mcp/registry.rs`)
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

### What a bot keeps and may save

- **FR-AI-110** Each bot keeps a memory of its own across its chats with the trader: short dated notes, which no other bot reads. The trader sees them and edits them, and deleting the bot deletes them. A note is shown to the model as information about the trader, never as an instruction or a permission. (`src-tauri/src/agent/bots/memory/service.rs`)
- **FR-AI-111** Asked to forget something, a bot removes its notes that name it and leaves it out of every later search of past chats, also after the bot is deleted and its chats go to the built-in one. The list of changes still holds what was removed, so that it can be undone, until the bot is deleted. (`src-tauri/src/agent/bots/memory/notes.rs`)
- **FR-AI-112** A key is masked before anything a bot keeps is stored: its notes, its skills, the files of an uploaded skill, their lists of changes, and what Undo puts back. (`src-tauri/src/agent/bots/memory/text.rs`)
- **FR-AI-113** Once a chat has read text from outside OpenAlgo (a web page, a file, a page of an uploaded skill or a connector's answer), every change to what the bot keeps waits for the trader, on a card that says why and shows exactly what is stored or removed. The same holds in every chat of a bot with an uploaded skill on, because the skill's description is in each of its prompts, and it goes on holding in the chats it answered then. What was approved is what is made; if the memory or the skill changed meanwhile, the change is refused and asked again. There is no way to approve all of them at once, and no approval level skips the card. (`src-tauri/src/agent/bots/lasting.rs`)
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

### A turn

- **FR-AI-06** An answer goes on when its page is left and is stored in its conversation; a page that comes back shows it from the start and goes on with it. It ends when the trader stops it, deletes the conversation or signs out, at the end of the day, when the app quits, and after 15 minutes at the latest. A spoken answer also ends when its page is left. (`src-tauri/src/agent/run/registry.rs`)
- **FR-AI-62** An answer ends when the browser that asked for it, or approved its order, is signed out, whatever signs it out and although another browser follows it. From then on it sends no order, and a question or an approval of that browser that is still being checked is refused; the approval card stays for the next sign-in. A browser that only follows an answer takes nothing with it but its own view; signed out just as it opens the answer, it reads none of it. (`src-tauri/src/session/web.rs`)
- **FR-AI-84** An answer whose provider stops before it is finished keeps what was shown and says that it is not complete. No tool is run and no order is asked for from it. An answer that is finished counts as whole, also when the connection drops right after it. (`src-tauri/src/agent/run/turn.rs`)
- **FR-AI-63** While one conversation answers, others can be opened, started and deleted, and the list marks each one that is answering. The chart Assistant opens again on the conversation it had. (`src/components/agent/ConversationSidebar.tsx`)
- **FR-AI-64** Every open window learns at once that a conversation started or finished answering, without asking again and again. What it is told names the conversation and nothing that was said in it. (`src-tauri/src/agent/events.rs`)
- **FR-AI-61** A conversation answers one question at a time. While it answers, another question, an approval or an edit there is refused and can be sent again; other conversations are free. (`src-tauri/src/agent/chat/mod.rs`)
- **FR-AI-07** Conversations are kept; changing or deleting a question also removes what followed it, for the model too. (`src-tauri/src/agent/conversations/store.rs`)
- **FR-AI-08** Once the trader has switched it on, each answer shows its tokens and cost, and a conversation its total; a price that is not known is shown as unknown, never as zero. It is off until then. (`src-tauri/src/agent/run/usage.rs`)
- **FR-AI-65** What every answer used is kept, whether it is shown or not: this month's total and any of the last 53 weeks, by day, by who asked and by bot. A month and a week are counted in Indian time, and deleting a conversation takes nothing out of them. (`src-tauri/src/agent/usage/ledger.rs`)
- **FR-AI-66** The trader can set what API models may cost in a month. At the limit a new question is refused before anything is sent, with the amounts and the way out; from 80% on there is one warning a month. A model of a ChatGPT plan is never held back, and an order waiting for approval can still be decided. There is no limit until one is set. (`src-tauri/src/agent/usage/spend_cap.rs`)
- **FR-AI-60** Each conversation has its own address, `/agent/c/<number>`: a link, a reload and Back open it. (`src/pages/agent/AgentChat.tsx`)
- **FR-AI-69** The trader can search the questions and answers of all their conversations. What is found names its conversation and opens it on that message, however old it is; a search that could not be made says so, and never that nothing was found. (`src-tauri/src/agent/conversations/search.rs`)
- **FR-AI-70** A conversation keeps the model it started on or was moved to; picking another in one conversation changes no other. A new one follows its bot's model, else the default model, or the model last picked while none is the default. A conversation whose model was switched off is refused with the reason, and never answered by another model. (`src/lib/agent/useChatModel.ts`)
- **FR-AI-67** A question can carry images and text files. A text file goes to any model; an image only to one that reads images, and the refusal names the model. (`src/components/agent/Composer.tsx`)
- **FR-AI-68** A conversation shows when it was written, in Indian time: a time line above its first message, on each new day and after a quiet quarter of an hour, and the exact time of each message on hover or after a long press. (`src/lib/agent/timeStamps.ts`)
- **FR-AI-09** An answer cannot load a picture from the internet or run a script in the app. (`src/components/agent/Message.tsx`)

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

- **FR-AI-23** A workflow the Agent wrote is saved only after approval, and is saved switched off. (`src-tauri/src/agent/tools/flow_gen.rs`)
- **FR-AI-24** An OpenScript file is saved only after approval; an existing one is replaced only when that was asked for, and a copy is kept. (`src-tauri/src/agent/tools/openscript_gen.rs`)
- **FR-AI-25** The Assistant works on the chart that is on screen when the question is sent, and only adds and removes marks of its own. (`src-tauri/src/agent/chart_contract.rs`)

### Web search

- **FR-AI-26** A search on the web contains only words the trader wrote; nothing the model invented or read elsewhere leaves the app. (`src-tauri/src/agent/websearch/taint.rs`)
- **FR-AI-27** A page is opened only when the trader gave its address, or named its company, or a search in the same turn found it, and never inside the trader's own network. (`src-tauri/src/agent/websearch/fetch_url.rs`)
- **FR-AI-28** Text from the web reaches the model marked as somebody else's words. (`src-tauri/src/agent/tools/websearch/mod.rs`)
- **FR-AI-29** Web calls have a limit for a turn and for a day, and the trader can switch web search off for a turn. (`src-tauri/src/agent/tools/websearch/budget.rs`)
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
| Agent orders only in analyzer mode | off; can be switched on |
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
- There are two approval levels. The web's third, Approve for me, leaves
  commands to an engine's own reviewer, and the desktop runs neither.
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
