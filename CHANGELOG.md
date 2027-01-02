# Changelog

All notable changes to OpenAlgo Desktop are recorded here. Versions follow
[Semantic Versioning](https://semver.org/).

## 2.0.0

**If you trade BSE futures or options at Shoonya or Zebu, read this before you
update.** Until now OpenAlgo sent an order for a Sensex future, such as
SENSEX28JAN27FUT, to the **Sensex 50** future, at these two brokers only. Its
price and lot size (75) were those of Sensex 50 too. From this version on the
name means the Sensex future. Update in this order:

1. Stop every strategy, Flow, script and scalping stop that trades a Sensex
   future at Shoonya or Zebu.
2. Look in your broker's own app for positions in Sensex and Sensex 50 futures,
   and close there what you do not want. In sandbox mode, close positions in
   Sensex futures in OpenAlgo.
3. Update OpenAlgo. It downloads the contract list again by itself.
4. Set up what you want to trade under its right name: SENSEX28JAN27FUT for
   Sensex, SENSEX5028JAN27FUT for Sensex 50.

**If you leave a strategy running across the update, its exit can open a
position in the Sensex future and leave the Sensex 50 one open.**

### Before you update: sandbox mode, Firstock and the Agent

- **Sandbox mode:**
  - Look at your open stop-limit (SL) orders. One whose trigger was already
    reached, and that still waits for its limit, waits for its trigger once more
    after the update. If you want it to work as a limit order right away, cancel
    it and place a limit order.
  - Your available funds can be lower after the update. OpenAlgo adds up the
    margin of your open positions, orders and GTT orders again at every start,
    and corrects the figure where it had drifted.
  - Orders from earlier days that are still open are listed in the Order Book,
    and **Cancel All cancels them too**. They were open before, but not shown.
  - If you ever go back to an earlier version, close sandbox positions and
    orders for a fraction of a coin first. The earlier version cannot read them.
- **Firstock:** daily candles already downloaded in Historify are dated a day
  early. Delete them and download them again.
- **Agent with a ChatGPT plan: sign in once more after the update**, under
  System, Admin, Agent Config, Models, ChatGPT plan. OpenAI's page opens in your
  browser and comes back to OpenAlgo by itself. Do it on the computer OpenAlgo
  runs on.
- **Agent with OpenAI-compatible or Ollama models at more than one server and
  one saved key: enter the key again after the update.** OpenAlgo used to send
  that one key to all of them. It cannot tell which server the key belongs to,
  so it sends it to none, and the model says which server needs its key. A
  server on this computer that checks a key needs it entered too. With one
  server, or with OpenAI, Anthropic or another provider from the list, there is
  nothing to do.
- **Agent: look in Diagnostics for an API key of your model provider.** Until
  now a provider that quoted your key in an error could bring it there. If you
  find one, replace the key at the provider, and check before you share a log or
  a screenshot.

### Brokers

- **Shoonya and Zebu: BSE futures and options have their full names**
  (openalgo#3001 for Shoonya; Zebu had the same fault). Sensex 50 was listed as
  SENSEX, M&M as M, BAJAJ-AUTO as BAJAJ, NAM-INDIA as NAM and GVT&D as GVT, and
  360ONE had no name at all. The Sensex 50 option SENSEX28JAN2728400PE is now
  SENSEX5028JAN2728400PE, and M28JAN27FUT is M&M28JAN27FUT. Orders for options
  and for these stocks did go to the right contract.
  - OpenAlgo moves these to the new name for you: in sandbox mode your
    positions, open orders, trades and GTT orders, and the positions and orders
    each strategy's book holds, so you can still close them. Where you hold a
    contract under both names, the old row stays as it is and the app log says
    so. **Sensex futures are not moved**, because that name belongs to the
    Sensex future.
  - Change these yourself: symbols in your watchlists, chart alerts, Flow
    workflow nodes and Chartink mappings; scalping stops and the scalping list
    (set the stop again); Strategy module strategies and OpenScript deployments
    (close a position a run holds under the old name from the Positions page);
    Action Center orders waiting under the old name (reject them and place them
    again); and Historify, where the stored candles stay under the old name (add
    the new one and download again).
  - In sandbox mode a Sensex 50 option at these brokers now pays BSE's rate for
    Sensex 50, as at the others.
- **Shoonya and Flattrade: shares have their real tick size** (openalgo#3001).
  It was a hundred times too small, such as 0.001 instead of 0.1 for RELIANCE
  on NSE. At Flattrade it holds from the next contract download.
- **Shoonya: currency charts above one minute show the real price**
  (openalgo#3001). USDINR was drawn at 9,390,000 instead of 93.90.
- **Shoonya: 2m, 45m and 3h charts open again** (openalgo#3001). Shoonya also
  sends bars from outside market hours, and one of them was enough to refuse
  the whole chart. Such bars are left out now, and a trade right after the
  close counts in the last bar of the day.

- **Firstock: seconds charts** (openalgo#3009). 1, 5, 15 and 30 second candles
  for the last two market days, and 2 minute and 3 hour candles. Do not add up
  the volume of 1 second candles: a second without a trade repeats the one
  before it.
- **Firstock: OCO orders.** Place, change and cancel a stop-loss and a target
  together through GTT. Firstock has no single trigger and does not share its
  list, and the GTT tab says so. Keep the trigger ID, or use the Firstock app.
- **Firstock: live order updates** when an order is accepted, filled, rejected
  or cancelled. Strategy P&L in Flow counts Firstock's Live trades from now on.
- **Firstock: complete charts.** Daily candles have the right date, and today's
  shows while the market is open. Futures and options have their open interest
  (it was always 0), the first day asked for is included, daily volume on NFO is
  in units, and 45 minute and 4 hour charts load. A request that fails is an
  error now, never a gap.
  - `/api/v1/history` no longer takes `4h` at Firstock, which has none. Charts
    still show 4 hours, built from shorter candles.
- **Firstock: a search for type EQ finds every share and index.** Nothing to do:
  the stored list is corrected on the first start.
- **Firstock: live prices connect again after a refusal** that used to stop them
  until the next login.

### Freeze limits

- **NSE's freeze limits are those of January 2027.** NSE takes no single order
  above its limit. 20 stocks change; the indices stay as they are.
  - Lower: APARINDS 1,500, APOLLOHOSP 2,250, BIOCON 50,000, FORCEMOT 900,
    GLENMARK 7,500, INDUSINDBK 21,000, KPITTECH 39,000, LAURUSLABS 8,500,
    LENSKART 29,000, NAUKRI 16,500, SRF 8,000, SUNPHARMA 10,500, SYRMA 13,000
    and WOCKPHARMA 9,000.
  - Higher: CGPOWER 34,000, COALINDIA 67,500, GMRAIRPORT 279,000, IOC 195,000,
    JSWENERGY 53,750 and KEI 7,000.
- **If you entered a limit yourself for one of these on the Freeze Quantities
  page, check it.** Your entry still comes first.

### Sandbox mode

- **A stop-limit order fills once its trigger was reached** (openalgo#2891,
  #2908). When the price jumped past the limit, the order stayed open and then
  asked for the trigger again, so it could miss its fill. Now it is a limit
  order from the first touch on and fills at its limit. From then on its trigger
  can no longer be changed; its price and quantity can.
- **Changing an order moves its margin.** A larger quantity or a higher price
  blocks more, a smaller one gives margin back. A change you do not have the
  funds for is refused, and the order stays as it was. A delivery sale cannot be
  changed to more shares than you hold.
- **A position holds only the margin it needs.** What an order blocked beyond
  that goes back to your available funds when it fills.
- **Crypto contracts keep their size.** The size (for example 0.001 BTC) is
  saved with the position, so its profit is right on the day it expires, when
  the broker no longer lists it. If a size is not known, the position stays open
  with its margin and the Positions page says why; a sandbox reset closes it.
- **Crypto orders can be for a fraction of a coin**, in the lots the broker
  lists. Flow and split orders still take whole quantities.
- **Crypto prices are shown in full**, not cut to two decimals.
- A position your logged-in broker does not offer is no longer tried again every
  minute at square-off. It waits until you log in to a broker that offers it,
  and the Positions page says so.
- With a crypto broker, the sandbox settings leave out square-off times and
  equity leverage, which crypto does not use.
- An order refused for its quantity says what a quantity has to be.

### When your internet drops

- **A button no longer waits for the internet and then acts by itself.** While
  the computer was offline, some buttons did nothing when pressed, and acted
  once the connection was back. **A strategy could start Live that way, long
  after you pressed Start.** It was so for Start, Stop, closing a leg and the
  kill switch of a strategy, for running a Flow workflow, and for the Agent's
  settings with its kill switch. Each now reaches OpenAlgo at once. Order forms
  and the buttons of the Positions page were never affected.

### macOS

- **What you export in the OpenAlgo window on a Mac is now saved.** Until now it
  was not: the page said "Downloaded", and no file came.
  That was so for the Order Book, Trade Book, Positions, Holdings, GTT orders
  and logs as CSV, a chart or the Sector Rotation map as a picture, Flow
  workflows, watchlists and saved chart layouts. The file goes to your Downloads
  folder; one with the same name is kept and the new one gets a number. The first
  time, macOS can ask whether OpenAlgo may use that folder: choose Allow. If a
  file cannot be saved, OpenAlgo says so.

### The Agent's bots

- **The Agent has bots.** Make one with New bot: a name, a job, a look, its own
  instructions, model, tools and connectors. The Agent you know is the bot
  OpenAlgo, with everything you had set. There is nothing to do before or after
  the update; your own instructions in the Agent settings hold for every bot.
- **A new bot may not place orders** until you switch on May place orders for
  it, and only if trading is on in the Agent settings too. Every order still
  waits for your approval. All bots share your order limits.
- **A new bot helps you set it up.** Pick a job, and it proposes its name,
  instructions, tools and a first automation. Nothing is saved until you save it.
- **Trade in the sandbox** lets one bot practise while OpenAlgo is Live. Its
  orders never reach your broker, and the approval card says so. In Semi-Auto
  they are filled in the sandbox as soon as you approve them and do not go to
  the Action Center.
- Archive a bot to put it away with its chats, or delete it: its chats go to
  OpenAlgo, and orders that wait for approval there are not placed.
- Each bot keeps a history of its settings, and you can put earlier instructions
  back.
- **Choose the skills of each bot**, and upload your own. A new bot starts with
  every skill off, and a skill you upload arrives switched off and runs nothing.
  The Agent you have keeps its OpenScript and Flow guides; there is nothing to
  do after the update.
- **A journal for each bot:** what it did on a day, what you approved and what it
  cost.
- **An approval level for each bot and each chat.** At Full access a new
  OpenScript or flow is saved without asking you, and starts nothing. Every bot
  begins at Ask for approval. **Orders wait for your approval at every level.**

### What the Agent remembers

- **Bots remember.** Tell one "remember that I trade only NIFTY weeklies" and it
  knows that in its next chat. No other bot reads it. You can read, edit and undo
  what it keeps.
- **Bots learn how you want a task done** and keep it as a skill that you can
  read, switch off or delete.
- **Ask a bot to forget something** and it is gone from its notes and from every
  search of its chats. The list of changes still shows it, so that you can undo;
  clear that list to remove it there too. The chats themselves, and the summary
  of a long one, stay until you delete the chat.
- **What a web page, a file, a connector or an uploaded skill may have asked for is
  kept only after you approve it.** A card shows exactly what is stored or
  removed, at every approval level.
- Optional: let bots notice what you say about how you trade, and keep your own
  sentence. It is off until you switch it on in the Agent settings, because every
  six messages it is one more paid call to your model.
- API keys are masked before anything is kept, and so is what you or a web page
  calls a password, a PIN or a token ("my MPIN is ...").

### Bots that come back by themselves, and the Inbox

- **Ask a bot to look again later**: at 3 o'clock, when NIFTY is above a level, or
  when an order has completed. It comes back to the same chat then. What waits
  stands above the message box, where you can cancel it. **Every order it then
  wants still waits for your approval.**
- OpenAlgo has to be open and you have to be signed in. What came due while it was
  closed starts late, and after 12 hours not at all. The Inbox says so.
- **Inbox:** one page for everything that waits on you, from every bot: orders to
  approve, questions, sign-ins, and what could not start, with the number beside
  its name. You can approve, reject or answer there.
- **Alerts:** a new group "Needs you" tells you on Telegram, WhatsApp, Slack or
  Discord that a bot waits for you. It says what an order would do, so it is off
  until you tick it on the Alerts page. What a bot says when it comes back can
  also be sent to a channel you choose.
- **An approval now also ends** when you switch between live and analyzer mode or
  connect another broker account after it was asked. Ask the bot again.

### Automations

- **Give a bot a task and it does it by itself**: at set times ("every weekday at
  9:20"), when an order of yours fills or is rejected, when TradingView or another
  service calls its address, or when a page you chose changes. Ask for one in the
  chat, or make it on the new Automations page.
- **Every order an automation wants waits for your approval.**
- Each run is a conversation of its own. Its result comes into the bot's
  conversation and, if you like, to Telegram, WhatsApp, Slack or Discord.
- The Automations page lists them by bot or as a week, with Pause all, a switch for
  each bot, Undo and Run now. What a bot set itself to look at again stands there
  too.
- An order you place in your broker's own app starts no automation.
- Like everything a bot does by itself, an automation runs only while OpenAlgo is
  open and you are signed in. When you quit, OpenAlgo names the automations that
  stop.
- A watched page needs no key of a search service: your own computer reads it.

### Talk to your bots from a chat app

- **Write to a bot from Telegram, WhatsApp, Slack or Discord.** Pair an app under
  System, Admin, Agent Config, Chat apps. Only the account you paired is answered,
  and a new OpenAlgo password or a reset of your account ends the pairing.
- **Approve an order from your phone, if you switch that on for the app.** It is
  one exact order, shown in full, once. It is off at first.
- Answer a bot's question there too. In Telegram and WhatsApp you can also answer
  what an automation's report asks.
- A picture, video or sound that a connector made for an answer arrives as a file.
- Ask for the week's tokens and spend with `/usage`.
- Do not type a password or a PIN into any chat.

### Move the Agent to another computer

- **Save your Agent as one file and import it on another computer**, in the
  Agent settings under Move your agent: every bot with its memory, skills and
  journal, your uploaded skills, connectors and settings. Files from OpenAlgo web
  can be imported too.
- **Your keys are never in the file.** Enter them again on the other computer.
  Chats are in it only when you tick them.
- **Everything you import arrives switched off.** You read what a file adds
  before anything is saved, and a bot that got notes, skills or instructions from
  a file asks you before every later save.
- Save one bot as a file from its menu, and bring one in from Create a new bot.
- Bring in skills from a zip file or a folder, and what another assistant knows
  about you: OpenAlgo gives you a question to ask it, and you paste its reply.
- Automations and price watches come along. They arrive switched off, without a
  webhook address and without orders, and you read each one, with its task and its
  time, before you import.

### The Agent's cards and charts

- **The Agent took an option's missing open interest for zero** and added it to
  the totals and the put-call ratio, in every version since 1.0.4. It now says
  how many values are missing and gives no total.
- Quotes, depth, funds, positions, holdings and orders show as cards, with the
  time in IST and a mark in analyzer mode. A card can read its figures again,
  and quotes and depth can go live.
- Ask for a comparison, a ranking or a trend of what the Agent read, and it
  shows the rows as a view. A value the broker did not send is marked as
  missing.
- **Ask for a dashboard, and the Agent puts one together**: figures, tables,
  charts, live prices and option chains in one view, with lists to change the
  symbol, expiry or candle size. The view then reads again from OpenAlgo, with
  no new question. What you pick is there when you open the conversation again.
  - A view only reads. It places no order, and its buttons only write into the
    message box: you read the text and send it, and an order still waits for
    your approval.
  - The line under a view says where its figures come from, and when they are
    your sandbox's. Numbers the Agent typed itself are marked "Numbers typed by
    the assistant", and a dashboard with a typed price or profit is refused.
  - Where a value is missing, the total is left open. It is not counted as zero.
- **There are no maps in a view.** The maps at hand show Gilgit, Skardu,
  Muzaffarabad and Aksai Chin outside India. The Agent ranks countries, states
  and cities with their figures instead.
- Cards in your earlier conversations open as before.
- Save a card as a PNG or a PDF.
- The Agent finds the near-month future of a commodity or currency by name, and
  can chart the last trading sessions you ask for.
- When something you ask for is switched off, the Agent names the switch and
  shows a button to its page.

### The Agent's conversations

- **An answer goes on when you leave the page** or open another conversation,
  and is there when you come back. It ends when you sign out, lock or quit. An
  order still waits for your approval and is never placed without it.
- **If a model provider stops in the middle of an answer, the Agent says that the
  answer is not complete** and takes no order or tool call from it. Before, such
  an answer looked finished, and with Google Gemini and Ollama an order in it
  went up for your approval. A finished answer whose connection drops at the very
  end is no longer forgotten.
- **Write while the Agent answers.** Your message goes into the running answer,
  waits for its turn, or stops the answer and goes first. What waits is listed
  above the box. It never approves an order, and after you sign out it waits for
  you. What waits for a bot you archive or delete is asked only when you send it.
- **An action that did not go through is always said under the answer**, with the
  reason. If it is not clear whether an order reached your broker, the Agent says
  so and asks you to check your order book and positions first.
- While the Agent works, one line says what it does in plain words. Its steps and
  reasoning are hidden at first. To see them: Agent settings, Show tool calls.
- **The Agent can ask you with buttons**, for example which expiry. What you pick
  is your next message and never approves an order.
- **Long conversations are no longer forgotten in silence.** Earlier turns are kept
  as a summary you can open. A ring beside Send shows how full the Agent's memory
  of the conversation is; there you can compact it, or start fresh in the same
  conversation and undo that. A summary is written by your model and counts
  toward the monthly limit.
- **Attach a PDF** for a model that reads PDFs, and a Word, Excel or zip file for
  any model. A PDF goes whole to your AI provider, with that one question only. The
  others are read on your computer, and only their text is sent.
- One model menu lists the models of every AI you have connected.
- Let a smaller, cheaper model of the same provider answer short questions. It is
  off at first: add that model, then switch on "Quick model for simple questions"
  in the Agent settings. It never prepares an order.
- Each question sends less text, so it costs less.
- Copy a table from an answer, or save it as a CSV file.
- Each conversation has its own address: reload, Back and a link open it.
- Search all your conversations (Ctrl+K, on a Mac Cmd+K). Search, Inbox,
  Automations and New chat stand in one row above them.
- A conversation you begin beside the chart is in the Agent page's list too, marked
  Charts, and goes on there.
- The Agent page fits a phone and a narrow window.
- Your own messages wear the bot's colour. You can switch that off in the Agent
  settings.
- Each conversation keeps its own model. Before, a pick in the model menu held
  everywhere; now a new conversation starts on the default model. If you want
  another one, make it the default in Agent settings.
- Attach a text file to a question on any model. Text pasted from a web page no
  longer has a blank line between each line.
- Conversations show when they were written.
- An API key that a model provider quotes back no longer reaches the log,
  Diagnostics or the conversation.

### The Agent's settings

- **Settings are sections with their own addresses**, one row for each setting
  with its state. Models show as cards on a phone.
- **Connectors: give the Agent data from services of your own.** OpenAlgo tests a
  connector before it saves it, keeps its key encrypted, and never offers a tool
  that reads as a trading or money action. Moving a connector to another server
  asks for its key again, and a request that may have arrived is never sent a
  second time.
- **Choose for each tool of a connector: Allow, Ask first or Blocked.** A tool that
  can change something, or that its service does not mark as only reading, always
  asks first. A tool that is new or changed asks until you allow it again.
- **The Agent can ask to do something at a connected service.** The card shows
  exactly what is sent. Nothing is sent before you approve it, and it is sent
  once. When no clear answer comes back, the chat says so and you check at the
  service.
- **Sign in to a connector in your browser**, or with a client ID and secret.
  OpenAlgo names the host that gets the access before you press Connect. From
  another computer this needs OpenAlgo Server at its https address.
- **A connector can show a page of its own in the chat**, such as a diagram it
  draws. The page is kept apart from OpenAlgo and reaches only its own connector,
  with each tool as you allowed it. To turn it off: Show its views in chat, on the
  connector's page.
- **Images, video and sound from a connector** show in the chat and can be
  downloaded. They are kept with the chat and removed with it.
- The Agent reads a long list from a connector whole, and can filter, sort and add
  it up without asking the service again. A view can show a connector's data if
  its tool is set to Allow.
- An answer lists the connectors, skills and web pages it used.
- **NSE India's data is back in the Agent, and on.** What the Agent looks up
  there is asked of NSE's own servers, so the words it searches for go to NSE. To
  turn it off: System, Admin, Agent Config, Connectors, NSE India, More actions,
  Turn off.
- **Usage:** see what the Agent used in any of the last 13 weeks, by day, by who
  asked and by who pays.
- **A monthly spend limit for API models**, in dollars, under Behaviour and
  limits. At the limit the Agent takes no new question for a model billed per
  token; a ChatGPT plan model goes on answering.
- Tokens and cost under each answer are off at first. To see them: Behaviour and
  limits, Show token usage in chats.
- **A key saved for one OpenAI-compatible or Ollama server is never sent to
  another.** Changing a model's address to another server asks for its key again.
- A model that you change while it is being tested is not marked as tested.
- OpenAlgo server: the ChatGPT sign-in is made on your own computer, with a small
  tool from the page and an import code that works once.

## 1.0.16

**If you trade commodities or currency at Fyers, read this before you
update.** Fyers counts these orders in lots, and until now OpenAlgo sent it
your units: an order for 100 GOLD, one lot, went out as 100 lots. This version
sends the size you asked for. Update in this order:

1. Stop every strategy, Flow and script that trades MCX or currency at Fyers.
2. Close those positions and cancel waiting GTTs in the Fyers app.
3. Update OpenAlgo.
4. Change every script that counted in lots to send units: 100 for one lot of
   GOLD, not 1.
5. Start them again.

Do not change a script before you update: the old version would send 100 lots.
A quantity that is not a whole number of lots is refused, and the message
names the lot size. **Not every old quantity is refused**: a script that still
sends 10 for ten lots of CRUDEOILM, where one lot is 10, now trades one lot,
without a message.

### macOS

- **A signed Mac app opens without the "damaged" or "could not verify"
  warning.** The release can now sign the app and have Apple check it, on Apple
  Silicon and Intel alike. The notes of each version on the GitHub Releases
  page say whether its Mac app is signed. A signed one needs neither the
  Terminal command nor **Open Anyway**: open the `.dmg`, drag OpenAlgo Desktop
  to Applications and start it; macOS asks once whether to open an app from the
  internet. The Windows installer is not signed yet.

### Brokers

- **Fyers: commodity and currency orders are the size you asked for**
  (openalgo#2929), in orders, modifications, GTTs and margins. The order
  book, trade book, positions and live order updates show units. Prices and
  P&L are as before, and so are NSE, BSE, NFO and BFO.
- **Fyers: symbols subscribed together with an index get their prices**
  (openalgo#2932). When an index and other symbols were subscribed at the
  same moment, such as NIFTY with its options, some of the others could stay
  without any live price. Index prices are unchanged.
- **Flattrade, Shoonya and Zebu: today's bar on a daily chart no longer drops
  to zero.** Before the market opens, the quote has no open, high or low yet,
  and OpenAlgo drew them as 0. Today's bar now waits for a full quote, as it
  already did for TradeSmart (#243, thanks to Kalaiviswa).
- **Fyers: the stop and target of an OCO GTT show their own prices**
  (openalgo#2940). The two limit prices were exchanged on the GTT page, and
  Modify sent them to Fyers that way. **If you modified an OCO GTT at Fyers
  from OpenAlgo, check its prices in the Fyers app.**
- **Zerodha, Angel One and Fyers (BFO): a single GTT at MARKET now has its
  limit around its trigger**, not around the price of the day you set it. A
  buy above the price, or a sell below it, could trigger and never fill
  (openalgo#2975). **Look at the single GTTs you already have there: they keep
  their old limit, also when you press Save on the GTT tab, which shows them
  as LIMIT.** If the limit of a buy is below its trigger, or the limit of a
  sell is above it, type a new limit there, above the trigger for a buy and
  below it for a sell. Or cancel the GTT and place it again.
- **Fyers: a symbol opened with market depth shows its last price**, on
  Charts, the Option Chain and wherever depth is shown (openalgo#2982).
- **Shoonya: every share, bond and index has the type EQ** in symbol search and
  the API, as at the other brokers (openalgo#3000). NSE rows showed their
  series there, such as SM or GB, and index rows INDEX. It holds from the next
  time you sign in at Shoonya.

### Orders

- **A stop-loss exit is no longer sent twice after an unclear broker error.**
  Brokers sometimes answer an error for an order that they did take, for
  example Angel One's "Something Went Wrong, Please Try After Sometime".
  OpenAlgo took that for a refusal and sent the scalping exit again three
  seconds later. Such an order, from any part of the app and at any broker,
  now counts as not confirmed, and OpenAlgo does not send it again by itself.
  - For an order of the scalping terminal, a strategy or an OpenScript run,
    OpenAlgo also looks in the order book. If the order is not there, the
    Health page asks you to check.
  - For any other order, placed by hand, over the API or by Flow, check the
    order book yourself before you send it again.
  - Clear refusals, like not enough margin, a price outside the band or too
    many requests, are still refusals.
- **HDFC Sky, HDFC Securities, 5paisa and Nuvama: a refused change or cancel
  no longer leads to a second exit.** These brokers then show the order as
  rejected although it still works. OpenAlgo now keeps following it, for
  scalping stops, strategies and OpenScript runs. The order may also have
  ended without the broker saying so. For a strategy or an OpenScript run
  nothing more is sent for its position until then; a scalping stop and Close
  still send what that order leaves of the position. OpenAlgo tells you once
  for each such order what to check. A scalping order you can mark as not
  placed on the Health page once it has ended, and the stop covers the whole
  position again. The Close leg button of a strategy says that an exit is
  under way, not that the leg is not open.
- **A split order over the API goes on after every error your broker states**,
  as on OpenAlgo web. This is new for two answers, after which 1.0.15 did not
  send the remaining parts: an IIFL Capital error code without an order number,
  and Angel One's rate limit. When the broker's answer is lost, or its server
  fails, the remaining parts are still not sent. No part is sent twice.
- **Firstock: an order goes out once** when the broker answers "rate limit"
  together with a server error. It could go out twice.
- **The message after an unclear answer says what to do.** When Paytm Money or
  IIFL Capital does not confirm an order, a change or a cancel, OpenAlgo tells
  you to check the order book before you send it again. It said "try again
  shortly", or showed the text of a web page.
- **The Positions page shows the broker's own words when Close or Close all
  fails**, not only "Failed to close all positions", so that you do not press
  it a second time and turn the position around.
- **Close All and F6 no longer say that everything is closed when your
  positions could not be read.** At INDmoney, AliceBlue, mStock, 5paisa and
  Samco, a failed read of the position book looked like an empty one. The
  scalping page now says which position was not read and that nothing was sent
  for it.
- **Close, Close All and F6 on the scalping page say when a part is not
  closed.** Right after an order, your broker's position book may not show it
  yet, or OpenAlgo cannot tell whether it does. It then sends only what is
  certain, so that nothing is sold twice, says how much was not closed or may
  still be open, and asks you to press Close again in a few seconds or in half
  a minute. Close on a row is for the quantity that the row shows.
- **Delta Exchange: a wallet that could not be read is no longer taken for an
  empty one.** Close on a spot balance says that the position could not be
  read, not that there is none. Close All closes the contracts and tells you
  that no spot balance was sold; `/api/v1/closeposition` then answers with an
  error (500), where OpenAlgo web answers with success.
- **Nubra: a position you carry in F&O, MCX or currency is found again.** Nubra
  calls an NRML position CNC, and OpenAlgo took it for another one. A scalping
  stop that was hit was removed without an order, the Scalping page and its
  Close All left the position out, and a smart order that asks for 65 bought 65
  more each time it was sent. The position book still shows Nubra's word.
- **Motilal Oswal: the Scalping page offers NRML only for F&O.** The broker
  has one product for F&O and carries it to the next day, and OpenAlgo shows
  it as NRML. An order you placed as MIS became an NRML position that the page
  did not list, and nothing was sold when the price reached its stop. An MIS
  order is now refused there before it is sent; analyzer mode has MIS as
  before. A stop you still have on MIS from an earlier version is removed once
  you are signed in to that account, and a message gives you its prices: set
  it again if you still hold the position. One whose contract has expired goes
  without a message. An MIS order of a strategy whose confirmation was lost is
  found there now, and stopping an OpenScript run closes the position it
  opened as MIS.
- **Samco: Close All and F6 on the scalping page also close a position you
  carried over from an earlier day.** They said that nothing was open.
- **Samco: when its two position lists show such a position in different sizes,
  the scalping page sends only what you hold for certain.** With both lists on
  the same side, a stop, Close, Close All and F6 there send the smaller size
  and tell you that more may still be open: look in Samco's app and close there
  what is still open. Otherwise the size is not known, also when both lists
  show 0 for a position you carried over, sold and bought again: they send
  nothing for it, which can last all day. Close All and F6 name the position,
  and the stop tells you when its price is reached. Close such a position in
  Samco's app. If neither list shows it at all, F6 cannot name it, so look in
  Samco's app. Stop of an OpenScript strategy also sends nothing while it cannot
  be sure of the size, and the strategy keeps running.
- **Samco: the Positions page still goes by Samco's list of today.** Look at a
  position you carried over in Samco's app before you press Close or Close All
  there, or use `/api/v1/closeposition`. While you have a scalping stop on any
  position, Close All and `/api/v1/closeposition` go by both lists, as F6 does.
- **The alert of a split order no longer says "All orders rejected" when the
  broker gave no clear answer.** It says that the orders may have been placed
  and asks you to check the order book, on Telegram, WhatsApp, Slack and
  Discord.
- **The message about a split order says how many of its orders were placed**,
  such as "2 of 3 BUY orders placed for SBIN", and is an error when not all
  were.
- **A WhatsApp message about a scalping stop is no longer lost just after
  OpenAlgo starts.** It waits up to two minutes until WhatsApp can send it.

### Scalping

- **A stop-loss, a Close and your Buy and Sell keys no longer sell the same
  position twice.** OpenAlgo counts every order of the Scalping page, also
  after you leave the page, change the stop or restart. A stop does not sell
  what your Sell key is selling already, and neither does Close. A second
  press of Close before the first is answered sends nothing.
- **You are told when a stop needs you**, on every page, on your alert
  channels and on the Health page: when the broker refuses its exit, gives no
  answer, or an exit does not fill. The row says **Trying again** or **Needs
  you** with the reason, also on a page you open later. For an order without
  an answer that may have closed your position, you are told again after 5 and
  15 minutes.
- **An order without an answer holds back only its own quantity**, for as long
  as the position book shows the whole position: the stop protects the rest
  and Close sells the rest. Once the position book shows the position without
  that part, nothing is sent for the rest either, because that order may still
  take it. The part in doubt is not sent again until the order book shows what
  became of it, or you mark the order as not placed on the Health page. A Buy
  without an answer holds back neither the stop nor Close.
- **What a message says of your stop is what the stop does.** Beside an order
  that is not settled it says that the stop still protects the position, or
  how much of it, or that nothing more is sent. It says so too when the stop
  cannot send anything: no prices reach OpenAlgo, you are not signed in to
  that account, or the position book cannot be read. When that changes for 10
  seconds, as long as the position is open, another message says so, and the
  Health page shows it when you look. You are asked to manage the position
  yourself only when nothing more is sent for it. When you may have to close
  it in your broker's app, the message says to remove the stop or the target
  in OpenAlgo first, because it could sell it once more.
- **A position with only a target is not said to be protected.** The messages,
  the row and the Health page say that no stop-loss is set, and that the
  target still closes the position, or what is left of it, when it is reached.
  Nothing closes it when the price goes the other way. With both set, you are
  told which of the two was reached. The window that Edit opens for such a
  position no longer shows a stop-loss of 0 or a very large number. You can
  set or change a target there without a stop-loss, on any position, and you
  are told before you save when that takes a stop-loss away.
- **What a message says of your position is what the position book shows.**
  When an order without an answer has turned it, you are told how much you
  hold on the other side now, that no stop protects it, and what Close does.
  When nobody knows what you hold, it says that.
- **The predefined stop-loss and target are set by OpenAlgo itself**, also
  when you leave the page or close the browser right after the order, and only
  for a position that is really there. Selling a part of a position, or an
  order the broker rejects, no longer changes the stop you had.
- **A predefined target that is no price no longer keeps the stop-loss beside
  it from being set.** On an option you sell at 8, a target of 10 points, or
  of 100% and more, is not above 0. The stop-loss is set, and you are told
  that the target is not, and why. An order that adds to a position leaves
  what you had set and it does not bring: with only a predefined stop-loss it
  no longer removes the position's target, and with only a target no longer
  the stop-loss.
- **A stop or target left from an earlier position no longer closes your new
  one.** When the earlier position is closed and the price is already beyond
  its stop or target, that is removed first, or the new order is not sent and
  you are told why. When your orders turned the position round, what was set
  for it is removed before an order that may turn it back, and you are told.
  When you sell 130 to turn 65 long into 65 short, the short has only what
  that order brings. With neither SL nor Target ticked, a stop or target that
  is still on the row of a closed position stays while the price has not
  reached it, and counts for the new position.
- **Close and F6 work while the broker is slow.** OpenAlgo waits at most 5
  seconds for the position book, then says so. They also say what they could
  not close.
- **Every stop you see is watched, or the row says that it is not**: Not
  watched, Not known, On hold, or Wrong side. Not watched is shown beside
  Needs you as well. A row on which neither a stop-loss nor a target is set
  says Nothing set. Prices are asked for again when the broker's feed refused
  the contract.
- A stop you change or remove while its exit is being sent tells you that it
  had already fired, and how much was sent. A stop that cannot be removed
  stays in force and says so.
- When saving or removing a stop gets no answer, the page no longer says that
  the position is not protected, or that the stop is still active: it says
  that this is not confirmed, and to go by what the row shows.
- A trailing stop keeps its last level when you change only the target.
- An exit whose cancel or change the broker refused no longer blocks the stop
  for the rest of the day.
- The questions before you quit or update, and the refusal of a broker switch,
  speak of positions with a scalping stop or target, and no longer promise
  that they are protected.
- **A stop no longer sells a position that an earlier order is still selling.**
  Several rare cases are closed. When your broker's order list could not be
  read and you were out of a position and in again, OpenAlgo took both orders
  for filled because the position looked the same. It now waits until the
  broker's trade list shows each order filled in full; until then the row says
  "On hold", and a message names the order to check in your broker's app. If
  that order is still open there, cancel it before you close the position
  yourself. At some brokers the trade list cannot show that an order has
  filled; the scalping guide names them.
- **An order without an answer is not given up while your broker's lists may
  still show it.** You cannot mark it as not placed while an order or a trade
  there may be that order. That includes one that does not say its contract or
  whether it bought or sold, as at IndMoney and Rupeezy, and one in a contract
  that OpenAlgo does not know. The message says what to look at in your
  broker's app. OpenAlgo does not give a Live order up by itself either while
  one of your positions may come from it. When the broker does not return all
  of its order list or trade list, as can happen at HDFC Sky, Groww and
  IndMoney, nothing changes and you are asked to try again.
- **Orders whose confirmation was lost are found in more cases.** At Nubra
  their times were read as Indian time, though they are in UTC. At Delta
  Exchange and CoinDCX an order that filled just before midnight was missing
  just after it.
- **Set and Edit open the stop-loss window again on a Live position.** Until
  now this replaced the whole app with an error screen, F6 and Close All
  included.
- **The page acts only in the mode it shows.** If OpenAlgo is switched between
  Live and Analyzer from Telegram, the API or an AI client while the page
  still shows the old mode, your next order, Close, Close All, Cancel All or
  change to a stop is refused. Nothing is sent, the page says which mode
  OpenAlgo is in and shows it, and One-Click goes off until you turn it on
  again.
- **A sandbox position never shows as a Live one just after a switch.** The
  page reads your positions again after every switch, and each time you open
  it, before you can close one from its row. While it has not read them it
  says so, instead of showing that you hold nothing.
- **A price, average or P&L your broker has not given shows as `--`**, not as
  0, which could read as a large loss. A stop on such a position is measured
  from the last price its row shows. The day's P&L and MTM show `--` until
  your trades have been read.
- **The stop-loss window says when saving moves a trailed stop back** to the
  price it was set at, with both prices.
- **Every way to close a position asks its scalping stop first**: Close and
  Close All on the Positions page and in Charts, `closeposition` over the API,
  Telegram, WhatsApp, a workflow and the Agent. A stop that fires at the same
  moment and one of these no longer sell the position twice, in Live and in
  Sandbox. Close All then also says when a part may still be open, when a
  position from a Scalping order that has just filled is not in your broker's
  position book yet, or when your broker did not return the positions of an
  exchange. It closes one position after the other and reads each again first, so
  one that your broker shows as closed by then is not sold a second time. If it
  cannot be read, OpenAlgo asks once more after a second; then nothing is sent for
  it and the message names it. **Your broker can show a position for some seconds
  after it was closed, and Close All goes by what it shows.** Without a scalping
  stop, such a position can be sold twice: wait until one that you or a strategy
  has just closed is gone, and do not press Close All twice in a row. An order
  with a quantity of its own does not ask the stop, such as one from a chart:
  right after a stop has fired or after a Close, wait for the position to go
  before you send one.
- **What a workflow holds ends when a scalping stop, a Close, F6 or a Sell of all
  of it closes the position.** Its Strategy P&L went on holding what was sold,
  and its own exit could sell it again. While a part of the position may still
  be open, the workflow keeps what it holds until an exit has closed all of it.

### The look, as in OpenAlgo web (openalgo#2958)

- **The side menu folds from its top.** The button is beside the OpenAlgo
  name. Folded, the logo is the button that opens it again, so it no longer
  leads to the Dashboard: that is the first icon under it.
- **Scroll bars show only while they are in use**: while you scroll, and while
  the mouse is on their place at the edge, so you can still drag them.
- **The striped line along the top edge in analyzer mode is gone.** The dark
  petrol blue, the dashed lines and the **Analyze** badge still tell it from
  Live. If you looked for the line before an order, look at the badge.
- **Trading is now called Charts**, at `/charts` (openalgo#2962). Old links and
  bookmarks to `/trading` still open it, with the symbol they name.
- **The account menu no longer repeats the side menu** (openalgo#2963). It
  lists only pages you cannot already see, and Check for Updates.

### Positions by strategy (openalgo#2972)

- **Positions shows who holds each position**, in Live and in Sandbox: a
  strategy, or the page of OpenAlgo you placed the order from, such as Charts,
  Scalping or Option Chain. An order that came without a strategy's name reads
  OpenAlgo. Manual is only what no order of OpenAlgo explains, such as a trade in
  your broker's own app. Group and filter by strategy, see each share of a
  position that several hold, and export it with the name.
- **Your own pages count as one holder.** What you bought from Charts and sold
  from Scalping is closed. Close asks first when a strategy and somebody else
  share the position, and names each share.
- **A share shows an average price and P&L only when OpenAlgo knows them**,
  otherwise `--`.
- **A strategy tried in Sandbox no longer counts those trades in Live.** Strategy
  P&L in a workflow added both together, so an exit could fire on shares you did
  not have.
- **Close is a close for a workflow's Strategy P&L too.** It went on showing the
  position as open, and an exit built on it could sell a second time. An intraday
  position now also ends with its day. A position the Agent closes counts the
  same way.
- **Nubra and Motilal Oswal: a strategy's F&O position is found although the
  broker shows another product for it.** Nubra shows NRML as CNC, and Motilal
  Oswal shows every F&O position as NRML, also one bought as MIS. Positions names
  the strategy, Close asks first and ends what a workflow holds, and Strategy P&L
  has the price of the position. At Motilal Oswal, Strategy P&L now says NRML for
  what a workflow buys as MIS, and still counts it the next day, as the broker
  carries it. **Before you update there, close F&O positions that a workflow
  bought as MIS on an earlier day.** Strategy P&L shows them as closed after the
  update, so an exit that reads what is held does not sell them.
- **Close asks first while a running strategy holds the position.** A strategy
  that runs on the Strategies page, and an OpenScript strategy that runs in
  Charts, do not know of your Close: their next stop-loss, target, square-off or
  exit can sell the same quantity again, which opens a new position the other
  way. The question names the strategy, says that, and says where to close the
  position instead: Close leg or Stop on the strategy's page, or Stop in the
  Strategies panel in Charts. You can still go on; the strategy then still sends
  its own exit later. Close All names every such strategy. This is so on the
  Positions page and in Charts, in Live and in Sandbox. If OpenAlgo cannot read
  what your strategies hold, it asks too. The scalping terminal does not ask.
- **That question says what is true at that moment.** It also comes while the
  strategy's entry has not filled yet, or has had no answer, and while its exit
  is on its way or waits for your approval. If Close leg or Stop cannot close the
  position then, or OpenAlgo does not watch it, the question says so instead of
  sending you there.
- **A Close never replaces a question that is open.** If you press Close on two
  positions quickly and both need a question, OpenAlgo asks about the first and
  then says that the other was not closed.
- **What filled of a cancelled or rejected order counts.** If 40 of 100 shares had
  filled before an order ended, Strategy P&L and Positions counted none of them.
  An order of a strategy on the Strategies page or of an OpenScript strategy
  that had no answer at first counts too, once it is found in the broker's order
  book. A workflow's order without an answer is still not counted.
- **After Close All in Live, stop or check workflows that sell what they hold.** A
  delivery or NRML position still counts as held there, because the broker does
  not say which orders it sent, and their exit could sell it again.
- **Close and Close All act only in the mode you see**, on the Positions page and
  in the charting terminal: in its dock, and with Close position and Reverse
  position in a chart's right-click menu. If OpenAlgo was switched between Live
  and Sandbox somewhere else, nothing is closed and a message says so. A question
  that is open during the switch goes away, and so does an open right-click menu.
- **A Sandbox GTT belongs to who placed it**: the order it sends when it triggers
  counts for that strategy or page.
- **API: the answer to a split options order says the mode of each part**
  (`mode` in each row of `results` that was placed), as OpenAlgo web does.
- After the update Positions may ask once whether an older position was Live or
  Sandbox. Until you answer it counts in both, as before.

### Order Book and Trade Book by strategy (openalgo#2996)

- **A Strategy column in both books**, in Live and in Sandbox, says which
  strategy sent each order, or which page of OpenAlgo you placed it from, in the
  same words as Positions. **Manual** is only an order OpenAlgo has no record of
  sending, such as one from your broker's own app. Orders of the last 30 days
  that OpenAlgo recorded have their name at once.
- **Filter by strategy** in Filters, off until you choose one. The counts above
  the table follow it, and Export writes the strategy as the last column.
- **Cancel All says how many open orders your filters hide**, because it cancels
  those too.
- **An order that closes a position says who sent it**: Positions for Close,
  Square-off for Close All, and Scalping for a position with a scalping stop,
  which the scalping terminal closes. At Fyers and CoinDCX, Close All in Live
  reads Manual, because these brokers give no order numbers for it.
- **Both books refresh by themselves after Close and Close All in Live**, as
  they did in Sandbox.

### Freeze limits

- **NSE's freeze limits are those of December 2026**, for the indices and every
  F&O stock (openalgo#2997). NSE takes no single order above its limit.
  BANKNIFTY is 600 (was 900) and FINNIFTY 1,200 (was 1,800); NIFTY stays at
  1,800 and MIDCPNIFTY at 2,800. 55 stocks have a lower limit, such as SBIN with
  22,500, and 70 a higher one, such as RELIANCE with 20,000. 36 symbols new in
  F&O have a limit now.
- **A scalping stop on more than 600 BANKNIFTY or 1,200 FINNIFTY could be
  refused**, because OpenAlgo still split its exits by the old limits. The same
  held for the 55 stocks.
- **If you entered a limit yourself on the Freeze Quantities page, check it.**
  Your entry still comes first: a BANKNIFTY entry of 900 is above what NSE takes
  now. Change it to 600, or delete it to use the built-in limit.

### Sandbox charges

- **BSE's new charges start by themselves on 1 January 2027.** Sensex and Bankex
  options cost Rs 3,550 per crore of premium in place of Rs 3,250, and BSE shares
  Rs 300 per crore on each side in place of Rs 375. Sandbox trades, the Brokerage
  Calculator and the charges API use the rate of the day (openalgo#2998). Trades
  already made keep what they paid.
- **Sensex 50 and stock options on BSE pay their own rate**, Rs 500 per crore of
  premium. The sandbox charged them the Sensex rate. The Brokerage Calculator
  asks for no symbol, so it still prices every BSE option as a Sensex or Bankex
  one.

### Calendar

- **The 2027 market holidays are in** (openalgo#2968). On 1 January 2027 MCX
  closes at 17:00; shares, F&O and currency trade as usual. Days you added or
  changed yourself are kept. Diwali, 29 October 2027, shows as closed until
  the exchanges publish the Muhurat times.
- On a day MCX closes early, sandbox mode still squares off intraday MCX
  positions at the usual time. Close them yourself before 17:00 on 1 January.
- **A scheduled script on a crypto symbol now starts on NSE holidays too.**

### Strategies

- **A strategy keeps its stop when the broker refuses to turn a position.**
  When an opposite alert turned a long into a short and the broker refused
  the closing order, OpenAlgo no longer watched the old position: no
  stop-loss, target or trailing stop, and its loss was missing from the
  overall stop-loss, the overall target, the profit lock and the daily loss
  limit. Now it keeps all of them until it is closed, also after a restart.
  The event says what is still open, at which price its stop-loss is, and how
  to close it: Close leg closes the new position too, if that has filled; a
  `long_exit` or `short_exit` alert closes only the old one. If both orders
  were refused, the same alert can turn the position again.
- **A partly filled entry is not closed twice.** If OpenAlgo was restarted
  while an entry had filled only in part, and that part was then closed, a
  later report from the broker could open the strategy's leg again with a
  quantity you no longer held, and its stop-loss or Stop sent a second closing
  order. Now only what is newly filled is added. The strategy waits for the
  rest of the entry, watches what fills with its stop-loss, and tells you.
  Close leg on the strategy's page can then be used again; it stayed off after
  the first exit.
- **When the broker refuses to change or cancel an entry, the message says what
  the leg still holds**, and that its stop-loss, target and square-off still
  watch that part. It said that the leg sends no exit, and to close the position
  at the broker, which could close it twice.
- **"Trail SL to entry" no longer switches off the overall stop-loss for a leg
  that is already being closed.** This could happen when one leg hit its stop
  while the closing order of another was at the broker. If that order is
  refused, the leg's stop moves to its entry then.
- **A restart just after a closing order had filled no longer leaves a strategy
  unwatched.** If the broker had reported the order as filled but not yet as
  complete, OpenAlgo could not read the strategy back, and its other legs had no
  stop-loss.
- **Close leg says what it closed.** When it closed one side of a turned
  position and could not close the other, it answered "Exit refused", as if
  nothing had been sent.
- **An order without an answer no longer reads as protected.** Until an
  order of a strategy that the broker did not confirm is settled, OpenAlgo
  sends no stop-loss, target or square-off for its position. The strategy's
  events, Close leg and the Health page now say so.
- **An alert repeated after a restart sends no second entry** while the first
  one is still working or has no answer from the broker.
- **Close leg works again after a cancelled exit**, and after the strategy has
  entered the same leg a second time. The button stayed off with "Leg is not
  open" although the position was open. It is also offered when a change of
  side was refused by the broker and the old position is still held.

### Flow, Arbitrage and AI clients

- **Flow: a run says when a leg of a Multi-Leg node is missing.** The run is
  marked as failed and its log names the leg, or says that it may be placed
  when the broker did not confirm it. Until now it read as a success, or as
  "node failed" alone. If at least one leg is confirmed as placed, the next
  nodes still run, so your stop or square-off goes out; one you drew for the
  missing leg goes out too. If none is confirmed they do not run, also when a
  leg may be at the broker: look in the order book, and place your stop
  yourself if the leg is there.
- **Calendar Arbitrage** says that both legs are sent together, not the BUY
  first.
- **AI clients over MCP: Supertrend is read the right way round.** The bullish
  screen found falling stocks and the bearish one rising stocks, and a turn
  was named by the wrong side (openalgo#2986).

### The AI Agent

- **Exa can search the web for the Agent** (openalgo#2999). One Exa key finds
  pages, opens a whole page and writes an answer with its sources. Store the key
  under Web search in the Agent's settings. If you choose Exa or Perplexity as
  the search provider, it also writes these answers; if it fails, the other one
  is asked, and the Agent says so.
- **The Web search settings say who does each job**, and who takes over before
  you remove a key. When your account at a provider has no credits left, the
  Agent says that too.
- **The Agent shows you all of what it is about to save.** Before you approve
  a script or a workflow, the card now has the whole text, line by line. It
  used to cut a script short and gave only the number of nodes for a workflow.
  If something cannot be shown, the card says what and why, and Approve stays
  off.
- **The Agent does not save a password, key or token in a workflow.** It says
  where it found one and asks for a placeholder there instead; you enter the
  real value in Flow. The list of steps in the chat does not show the value
  either. A workflow or script with invisible characters that make it read
  differently from what it does is not saved.
- **The Agent sends the same order once, also when prices or the broker are
  slow.** If you approved the same order twice, in two chats or side by side,
  a slow price or a slow answer from the broker could let it out a second
  time. Now the second one is refused, for 10 seconds or for the time set in
  the Agent's limits, counted from when the first was placed to when you
  approve the second. While the first is still waiting for the broker, the
  second is held back for up to two minutes. The Agent says why nothing was
  sent and to look in the Order Book first; if you do want the order twice,
  ask for it again. An order the broker refused holds back nothing, and a
  sandbox order does not hold back a live one from another chat.
- **The card for a close names a running strategy that holds the position.** Its
  stop-loss, target or square-off can sell the same quantity again, so the card
  says where to close it instead.
- **Live combinations of MCX and currency options use the right future.** The
  Agent measured a straddle or strangle against the nearest month's future,
  even for options of a later month, so the price of the underlying and the
  at-the-money strike could be wrong. It now uses the future of the options'
  own month.

**The AI Agent's own new layout**, announced for this version, comes later, in
1.0.17 or after it.

### Dependencies

- domutils 4.1.2, for three Dependabot alerts (GHSA-42h4-gpjh-8xhf,
  GHSA-pvqx-4ghw-x6gp, GHSA-qx47-vpjg-465w): before 4.1.0 a deeply nested
  document could keep it busy for a very long time. It belongs to the SVG
  optimiser, a development tool, and does not ship in the app. OpenAlgo web
  has the same override (web #2901).
- ws 8.23.4, for two Dependabot alerts (GHSA-rx28-c24h-x234,
  GHSA-w7p6-25gg-jppr): before 8.23.2 the other end of a WebSocket could fill
  its memory or stop the program. It is used only by tests and by Node: the
  app's pages use the WebSocket of the window they run in, so it does not ship
  in the app.

## 1.0.15

**On a Mac, this version needs macOS 13.3 or later. Do not install it on an
older one: it will not open there.** If you use OpenAlgo in Chrome because its
own window stays blank, that is your Mac's older macOS (#260). Choose Later in
the update window and keep the version you have. It goes on working in Chrome
as it does now, with the blank window left open, but it gets no more fixes. To
use this version, update macOS first, or use OpenAlgo web. On macOS 13.0 to
13.2, macOS's own free updates are enough. Every other system is as before.

### A new look, the same as OpenAlgo web's

- **Every page has OpenAlgo web's new design** (openalgo#2864 and its
  follow-ups): a side rail or a top menu, whichever you choose, a status
  strip, new colours and type, and a bottom bar on a phone. There are three
  looks: Live light, Live dark and Analyzer. The desktop's own screens, such
  as Server Settings, the update dialog and the tunnel's approval page, have
  it too. The AI Agent's pages have the new frame and colours; their own new
  layout comes with the Agent work in 1.0.16.
- **A new version is announced in the header of every page**, the charting
  terminal, the Flow editor, the Playground and Historify included, by an
  arrow beside your account. The notice that floated over the bottom-right
  corner is gone.
- **Historify and the Playground have Check for Updates in their account
  menu**, as the other pages do.
- **Messages name the page to go to by its new place in the menu**: the
  Telegram, strategy, IndMoney sign-in and Profile pages.
- **The Security page says when it could not read something.** It showed no
  bans and the built-in thresholds, which Save would have stored over your
  own. Now it says that part is not known and offers Try again.
- **Pages work from the keyboard and with a screen reader**: controls have
  names, wide tables scroll from the keyboard, and symbol search results can
  be picked without a mouse. Some small text is a step darker or lighter than
  the web's, so that it can be read.

### Your positions and orders

- **Scalping: moving through a list with the arrow keys no longer places an
  order.** With One-Click on, an arrow key pressed in an open Strike, Product
  or Segment list, on a book tab or in the stop dialog also sent a market
  order. So did an arrow pressed with Alt, Ctrl, Cmd or Shift, such as Alt and
  Left for Back. Now only an arrow pressed alone, with nothing open that uses
  it, is an order. F6 (close all) and F7 (cancel all) work everywhere, as
  before.
- **Chart: a position is closed only in the mode it belongs to.** Just after a
  switch between Live and Analyzer, the chart could draw the other mode's
  position again for a few seconds, and its close button would have sent a
  real order for a sandbox position. The old position is no longer drawn, and
  its close button sends nothing.
- **Closing a position tells you which stop orders are still open on it**
  (#253). A stop order you placed stays when its position is closed, and can
  open a new position the other way when it triggers later. Now a message names
  each one after a close on the Positions page, the chart, the terminal's dock
  or the scalping terminal, after Close All and F6 too, in Live and in Analyzer
  mode. After Close half on the chart it names a stop that is larger than what
  you have left. Nothing is cancelled for you. If the order book cannot be
  read, the message says so.
- **A switch between Live and Analyzer never leaves the other mode's money on
  screen.** The Dashboard and the P&L Tracker clear their figures at once and
  read again; when that read fails they show `--`. The GTT tab and the stops on
  the scalping page follow the same rule.
- **A failed refresh no longer empties the page.** The order book, trade
  book, positions and holdings keep the rows last read and say when that was.
- **Option Chain: a figure that did not come reads `--`**, not 0.00 or 0:
  price, bid, ask, spread, quantities, open interest, volume and Greeks. An
  open interest or a volume of 0 that the broker sent still reads 0.
- **Flow: Run Now asks first in Live mode.** One press used to run the
  workflow at once, with real orders. Now it names the workflow, says that it
  can place real orders with your broker, and waits for your answer. In
  Analyzer mode it still runs at once. If you switch to Live while such a run
  waits, its next orders are real, as before. Schedules, price alerts, order
  updates and webhooks start a workflow as before, without a question.
- **Flow: the Schedule node says what Start and End do.** They replace the
  exchange's own hours, and a new node has 09:15 to 15:15, so a workflow for
  MCX evenings or crypto needs both times changed as well as the calendar. The
  node used to say that it took the exchange's real hours by itself.
- **A new password names everything you set up again.** The list left out Flow
  webhooks, whose alerts are refused until you give them a new secret, and
  Slack, Discord, the ngrok tunnel, the Agent's model keys and your phones and
  TVs.
- **Losses in a downloaded CSV are numbers**, so a spreadsheet adds them up,
  and the file is named by the date in India.
- **Each running strategy shows the side it was started on**, Live or
  Analyzer, whatever mode the app is in now.
- **The strategy kill switch also stops a run that is just opening**, and a
  strategy of several legs sends no further entry once a stop was asked for.
- **A strategy's daily loss limit counts Live and Analyzer runs apart.** A
  profit in sandbox mode no longer lets a Live run lose more before it is
  closed.
- **An order is recorded even when the page that sent it is closed.** When you
  closed or reloaded a page, or a script gave up waiting, before your broker
  had answered, OpenAlgo stopped working on that request. The order could be
  at your broker and missing from OpenAlgo, a strategy could stop between two
  legs, and Stop or the kill switch could end before every position was
  closed. Now every request is carried out to its end and recorded.
- **Quitting OpenAlgo no longer cuts a square-off in half.** If you quit while
  a strategy was closing its position, the first leg could be closed and the
  others left open; a scalping stop that exits in several orders could send
  only the first of them. Now OpenAlgo starts nothing new and waits up to 18
  seconds for the orders on their way: every exit is sent, and your broker's
  answers are recorded. With no order on its way it quits at once.
- **After a crash, OpenAlgo looks for a strategy order that was on its way**
  in your broker's order book, and never sends it again by itself. When it
  cannot tell which order it was, as with Zerodha, Angel One, Kotak and the
  XTS brokers, it lists it under **Unconfirmed Orders** on the Health page.
  Check it in your broker's order book before you mark it "not placed". A
  strategy that was cut off before its first order can be started again.
- **An unconfirmed entry from an earlier day is no longer taken for one that
  was not placed.** The next day your broker's order book is empty and shares
  bought for delivery are in your holdings, so a strategy could buy them a
  second time. OpenAlgo now keeps the order under **Unconfirmed Orders** until
  you have looked.
- **Orders are checked only in the books of the account they were sent
  through.** If you saved the keys of another account at the same broker, its
  order book could settle a strategy's or a scalping stop's order wrongly.
- **The strategy kill switch says when a start is still in progress**, so you
  know to press it again. If OpenAlgo cannot read whether a strategy was
  stopped, it sends no entry.
- **A second tap on Telegram's "Yes, close all" does nothing**, so positions
  the first tap is closing are not closed twice. The bot answers that the
  question was already answered and how to ask again.
- **The P&L Tracker says what it could not read**, a symbol without candles or
  the positions carried from before, where it left them out silently.
- **An MCX option stays in the expiry lists until its evening session ends**
  on the day it expires.
- **A damaged Historify file no longer keeps the app from opening.** It is set
  aside, never deleted, and the Health page says where it is. If the disk is
  too full for a new one, it goes back where it was. If the app's
  data cannot be opened for another reason, a window says which file and why.
- **Crypto baskets and split orders take a fraction of a coin** in Live mode.

### OpenAlgo on your own server

- **Automatic security updates are no longer reported as off when they are
  on.** The installer could end with "Another file in /etc/apt/apt.conf.d
  turns automatic updates off" on a server where they run every day; the
  updates themselves were never affected.
- **The installer's last line opens the setup form.** It says to open
  `https://<your domain>/setup`; the front page it named before is two
  clicks away from the form.
- **A domain change that fails leaves the old domain working.**
  `change-domain.sh` puts back the addresses, the nginx site and the running
  instance when any step fails, on Ctrl+C or when the SSH session is lost,
  and says what state the server is in; the same command run again carries
  on. The saved copy of the old site is never written over. A server on
  which 1.0.14's script stopped half-way is finished, or taken back to its
  old domain, by the new one.
- **An update on a Docker host brings everything to the new version.**
  `update.sh` also updates `openalgo-ctl` and the nginx files there, from
  the release's signed package, and removes the images of earlier releases,
  which filled the disk over time. The image each instance ran before stays,
  for going back.
- **The installers use only released files.** A script downloaded with
  `wget` took one of its files from the development branch; it now takes it
  from the release it installs. The documented commands are the same.
- **Check for Updates on a server names the update commands** instead of the
  release page.
- **Behind Cloudflare's proxy, one command counts your visitors.**
  `sudo openalgo-ctl cloudflare on` has nginx take the visitor's address
  from Cloudflare, for request limits, sign-in attempts and bans, on
  requests from Cloudflare's own addresses only. It is off unless you turn
  it on; `update.sh` keeps the addresses up to date. It is refused while the
  record is DNS only: a stranger could then choose the address OpenAlgo
  counts for them. The same goes for `cloudflare-real-ip.conf`, the file the
  user guide had you write by hand: **delete it if a domain on that server is
  DNS only** (docs/user/own-server.md).
- **fail2ban never blocks Cloudflare at OpenAlgo's sign-in.** If you had it
  watch the sign-in and later put your domain behind Cloudflare's proxy, ten
  wrong passwords could block one of Cloudflare's addresses, and many
  visitors with it, for an hour. `update.sh` adds Cloudflare's addresses to a
  server where this is already on, lifts such a block if there is one, and
  keeps the list up to date. Password guesses sent through Cloudflare's network
  are then held by OpenAlgo's own sign-in limits only, also where your domain
  does not use Cloudflare. SSH is protected as before.
- **Check for Updates on a server says how to update it.** It said "Could not
  check for updates" and offered Try again, which gave the same answer.
- **The image tag `1.0` moves when a release is published**, as `latest`
  does, no longer while the release is still a draft.

### Brokers

- **Upstox Plus: 30 levels of market depth** on NSE and NFO (openalgo#2898).
  An account without the plan keeps 5 levels.
- **Dhan Data APIs Pro: 200 levels of market depth** on NSE and NFO, for up
  to three symbols at a time (openalgo#2899). Beyond that, or without the
  plan, the book steps down to 20 levels and then to 5.
- **Nubra: quotes, market depth, charts and live prices come from Nubra's new
  market data service** (openalgo#2928). Nubra switches the old one off on **31
  December 2026**, and 1.0.14 and earlier use only that one: update before
  then.
  - The index price and the options' open interest stay after 15:30
    (openalgo#2902), so the option tools work in the evening.
  - A symbol Nubra does not know gives an error. It could show a price of 0.
  - A chart that could not be read whole says so instead of leaving out the
    days that failed.
  - 1 second candles go back about five trading days, as far as Nubra keeps
    them.
  - **Holdings show their quantity and last price.** Both read 0.
  - You need not download the master contract again: every index is found with
    the list you have.
  - **NIFTY100LOWVOL30 shows its own prices.** It showed those of the Nifty Low
    Volatility 50, which is NIFTYLOWVOL50 from the next master contract
    download on. Check alerts and strategies you set on it.
  - Live market depth has Nubra's own buy and sell totals, of the whole book
    and not of the levels shown, and the day's open, high, low and previous
    close. **A live quote no longer has the best bid and ask** (`bid`, `ask`):
    Nubra does not send them with it. Subscribe to Depth for them.
  - Live prices and order updates connect only to the address Nubra gives for
    your session. When Nubra gave none, 1.0.14 could send the session token of
    order updates to a Nubra test server.
- **Fyers: a long chart opens where your plan's history starts** instead of
  showing only an error (#261), and `TCS:50` streams 50 levels.
- **Dhan: daily and weekly charts of futures open again** (openalgo#2805). Dhan
  sends some daily candles whose close is outside their own high and low, and
  one of them kept the whole chart of CRUDEOIL, GOLDM, NIFTY or BANKNIFTY
  futures from being drawn. For a contract already in Historify, download the
  daily data again.
- **Historify: an incremental download gets the new days also when it starts
  before your Fyers plan's history.** The refused older days ended it every
  time. A schedule's run history names the days your plan does not hold.
- **Historify's Jobs list says what a download left out**, such as the days
  your broker's plan does not hold, and why a download failed. Such a job read
  only "completed" before.
- **An unconfirmed order that is in your broker's book after all**: the Health
  page says to manage it at the broker, and when it can be marked as not
  placed. It used to say that OpenAlgo picks the order up.
- **Zerodha, Angel One and Kotak: an order whose reply was lost could stay
  under Unconfirmed Orders although it was in the order book**: one part of a
  large exit from the scalping page, or an OpenScript order you approved in
  the Action Center. Both are found now.
- **"Not placed" is refused while your broker's book has an order that may be
  the one.** It could be accepted when OpenAlgo had closed before it saved the
  order's tag, or could not read the time in the book. It is also refused while
  your broker has not answered yet: the order could still arrive, and a second
  one be sent. This concerns the exit of a scalping stop and an OpenScript order
  approved in the Action Center.
- **Fyers: quotes are read while a chart of many years loads.** The chart uses
  at most 40 of the Standard plan's 50 market data requests a minute.
- **Zebu: SENSEX and BANKEX are listed** (#271).
- **Option chain: a price no longer drops to 0.00** when a depth update
  arrives before the first quote (#267, thanks to Kalaiviswa).
- **XTS brokers: every order carries its own tag** (#250), so an order whose
  reply was lost is found in the order book. It is never sent twice. If your
  broker leaves the tag out, OpenAlgo goes by the order's details, and only
  when a single order fits; an order you placed by hand in the broker's app is
  not taken for it.
- **XTS brokers: a contract list with an exchange missing is refused**
  (#251), and the symbols you already have stay.
- **AliceBlue: SENSEX, BANKEX and BSE stock futures and options show their
  price and chart** (#273). AliceBlue's list writes a contract's date in its
  own way ("14th JAN27"), and OpenAlgo stored these contracts under names
  nothing could find. After the next contract download SENSEX14JAN2775800CE
  is found, and SENSEX14thJAN2775800CE names nothing.
  - OpenAlgo moves these to the new name for you, right after that download:
    in sandbox mode your positions, open orders, trades and GTT orders, and
    the positions and orders each strategy's book holds, so you can still
    close them. A EURUSD option such as 1.05, stored as
    EURUSD29DEC2615CE, moves to EURUSD29DEC261.05CE the same way. Where you
    hold a contract under both names, the old row stays as it is and the app
    log says so.
  - A sandbox position in a BSE contract that expired before you updated
    cannot be moved or closed, and its margin stays blocked until you reset
    the sandbox.
  - Change these yourself: symbols in the `/trading` watchlists, chart
    alerts, Flow workflow nodes and Chartink mappings; scalping stops and the
    scalping list (set the stop again); Strategy module strategies and
    OpenScript deployments (close a position a run holds under the old name
    from the Positions page); Action Center orders waiting under the old name
    (reject them and place them again); and Historify, where the stored
    candles stay under the old name (add the new one and download again).
- **A broker session that has ended is noticed after you sign in**
  (openalgo#2682), for the brokers that say so with a code they document. A
  timeout or a fault at the broker never signs you out of it.
- **Nubra and Arrow: the margin calculator's reply carries the charges**, as
  OpenAlgo web's does.
- **CoinDCX: first prices are no longer skipped** when many symbols are
  watched at once, and a late one never replaces a newer live price.

## 1.0.14

OpenAlgo web's changes outside the AI Agent from 15 to 20 December (the
fixes of web release 2.0.4.3, and the web's login, security and cache
evals). **Telegram:** a bot you left running comes
back when you sign in even if Telegram cannot be reached then, and keeps
trying until it gets through; the Telegram Bot page shows when it tries
next. **Currency options:** BSE currency options (BCD) expire at 12:30 like
NSE's, and Strategy Builder and the straddle charts count a currency expiry
to 12:30. **Strike Profile:** no gamma flip is shown where every gamma is
zero. **CoinDCX:** a new crypto broker, the 40th: spot markets and USDT
perpetual futures with fractional sizes, and option prices, depth and
charts for BTC, ETH, SOL and XAUT. **RMoney:** signs in with your saved
Interactive keys, with one market data session for quotes, charts and the
live feed, and live order updates. **Zerodha:** NSE commodity (NCO) prices
in the live feed are right. OpenAlgo web's AI Agent work comes in 1.0.15.

### OpenAlgo on your own server

- **OpenAlgo Desktop now runs on your own Linux server**, as
  `openalgo-server`: the same app with no window, opened in a browser at
  `https://<your domain>`, trading with your computer off. Ubuntu 22.04 or
  newer (26.04 and 26.10 included) or Debian 12 or newer, on x64 or ARM64
  (tested on Ubuntu 22.04 and 24.04 and Debian 12 and 13): a `.deb` installed by
  `server/install/install.sh` (one trader) or `install-multi.sh` (several),
  or the Docker image `ghcr.io/marketcalls/openalgo-server`, installed by
  `install-docker.sh`. The installers set up nginx, a Let's Encrypt
  certificate and the firewall; `update.sh` updates outside market hours
  and rolls back what does not come up; `change-domain.sh` moves an
  instance; `openalgo-ctl` shows, restarts and backs up instances. The
  install guide is `server/README.md`; using it is in
  `docs/user/own-server.md`.
- **The same addresses as OpenAlgo web's server install**: the API and the
  app at `https://<your domain>`, the feed at `wss://<your domain>/ws`, the
  broker redirect URL `https://<your domain>/<broker>/callback`.
  TradingView, GoCharting, Chartink and Flow webhooks reach the server
  directly, with no tunnel.
- **Locked after every restart, as on the desktop.** After a reboot, an
  update or a crash, the API, webhooks and bots wait until you sign in.
- **Your account in the browser, as on OpenAlgo web**: when the
  installer ends, open your site and fill in the setup form. Until the
  account exists, whoever opens the site first can create it, so the
  installer says to do it at once; after that the form is closed for good.
  To lock the form until you open it, install with `--setup-link` (or
  answer yes to its question): the site then takes the form only from a
  one-time link (`https://<your domain>/setup#...`, 7 days) printed at the
  end, and `sudo openalgo-ctl setup-link` prints a new one, or locks the
  form later on a server installed without it. Scripted installs can give
  the account instead
  (`--admin-user`, `--admin-email`, `--admin-password-file` or
  `--admin-password-stdin`; the password never on the command line or in
  the install log). Every installer question is asked at the start.
- **Two-factor sign-in is optional, off by default** as on OpenAlgo web
  and the desktop app, and recommended for a server on the internet: turn
  it on on Profile, TOTP tab (after your password; the key is shown once),
  or over SSH. A lost phone: `sudo openalgo-ctl two-factor off`.
- **Safe on the open internet by default**: a forgotten password is reset
  only over SSH; each visitor
  has their own request limits and sign-in attempts; Remote MCP is off;
  the ngrok tunnel and the network-access switch are switched off;
  the app listens only behind nginx, and believes a visitor's address
  only from nginx, which proves itself with a secret only root can read,
  so no other program on the server passes for this computer or picks its
  own address; each instance sees only its own data folder; the image and
  the `.deb` are signed, and the installers refuse one whose signature
  does not check out.
- **OpenScript live runs on the server** use the same engine as the chart
  and the backtest, inside the server with no browser, with limits per run
  (memory, and time per bar) and at most five at once, so one script
  cannot hold up the others.
- **Updates, backups and logs**: `update.sh` updates between 00:30 and
  08:00 IST, so it never stops MCX's evening session, and only ever to a
  newer version; the backup it takes before an update is deleted once the
  update has started (or been rolled back), so no old copy of your login
  or keys stays behind; nginx logs no query strings.
- **The installers also harden the server itself**, as OpenAlgo web's
  do and further: security updates install by themselves (security fixes
  only; the server never reboots by itself and an update never restarts
  OpenAlgo), the kernel's network settings are tightened, the system
  journal keeps at most 1 GB, nginx speaks HTTP/2, hides its version, lets
  slow clients go and limits sign-in attempts (a page on another site
  cannot use up yours), and fail2ban, if you choose it, can also block
  addresses that keep guessing your OpenAlgo password (asked separately,
  and never offered behind Cloudflare's proxy). SSH is not changed
  unless you agree to make root sign in with its key only.
- The desktop app does not change, except for the sign-in and security
  changes below, which both builds share.

### Sign-in and security

These come from OpenAlgo web's login, security and cache evals and from
the security review of this release; both builds have them.

- **An authenticator code works once**: the same code cannot sign in, turn
  on two-factor sign-in or approve a device a second time. The codes used
  are kept in memory, so a restart forgets them.
- **Guesses at your password from many addresses are bounded together**:
  at most 20 failed sign-ins a minute and 100 an hour from everywhere but
  this computer, on top of each address's own limit. An address or a
  browser that signed in in the last 30 days is not held by that bound,
  however many addresses the guesses come from and also after a restart, so
  strangers cannot lock you out; sign-ins at this computer never wait. The
  browser you change your password in stays known.
- **Changing your password and your two-factor settings** are under the
  sign-in limits (5 a minute, 25 an hour per address). Strangers filling
  the account's bound cannot stop you doing either while you are signed
  in, and a signed-in browser gets at most five wrong passwords or codes
  an hour, from wherever it is used, before it is signed out, so a stolen
  session cannot be used to guess them; the answer that signs it out says
  so.
- **Automatic bans for missing pages** (off by default) no longer count the
  ones another site's page makes your browser ask for, or your own while
  you are signed in, so neither can get your own address banned.
- **The market data feed keeps its places for clients that sent their API
  key**: connections from the network or a tunnel that never do wait apart,
  in a small room that makes place for the next caller.
- **On the server, the stored authenticator secret is never sent to a
  browser**: Profile shows a new one only after your password, once, never
  cached, and turns it on only after a code from the app. The Chartink and
  strategy webhook addresses come back `no-store`.
- **At most five signed-in browsers**: a new sign-in ends the oldest, and
  Active Sessions shows the count.
- **Logging out ends a broker sign-in you started and did not finish**; a
  broker answering later goes back to Select Broker with an error.
- **Passwords stored with weaker settings are stored again** at your next
  sign-in, with the desktop's Argon2 settings (memory 19 MiB, 2 passes, 1
  lane; the web uses 64 MiB, 3 passes, 4 lanes).
- **The live update socket refuses other sites** (and `Origin: null`);
  every Flow answer is `no-store`.
- **Broker Configuration asks for each part of a joined key in its own
  box** (OpenAlgo web c58e6bde7): 5 Paisa (User Key, User ID and Client
  Code), Dhan and Flattrade (Client ID and API Key), Shoonya and Zebu (User
  ID and Client ID) and TradeSmart (User ID and App ID). OpenAlgo joins them
  the way the broker reads them, so you never type `:::`; a new key is
  saved only with every box filled, and leaving them all blank keeps the
  saved one. Each broker links to its setup page on docs.openalgo.in ("How
  to get your <broker> keys"); CoinDCX and Delta Exchange have none yet.
- **XTS brokers** (CompositEdge, RMoney and the others) keep the market
  data keys only once the sign-in stands, so the keys of another account
  never renew a live session.
- **Fyers** reads funds again after every order call, even one that was
  cut off.
- **CoinDCX's best bid and ask** follow the book when one side empties.
- **The broker pages ask for JSON** (OpenAlgo web 123499819): a visit
  after the sign-in has ended says so instead of showing a blank page.
- **Building from source needs a Node.js from the December security
  releases** (22.24.0, 24.24.0 or 26.15.1 or later, OpenAlgo web
  71e8b2cbd), and the test coverage tool's semver is 7.8.6
  (GHSA-rfgr-cjwv-66j6, OpenAlgo web 170d6abc9). The app ships no Node.js.

### Compatibility with OpenAlgo web

This release carries the OpenAlgo web pull requests below; the sections
after this one describe what each changes for you.
`docs/web-sync/sync-2026-12-18.md` lists every web commit from `93dd8287f`
to `c3ebf2976` with what the desktop did with it, and
`docs/web-sync/sync-2026-12-18b.md` those from `c3ebf2976` to `5a2b53c22`,
`docs/web-sync/sync-2026-12-19.md` those from `5a2b53c22` to
`166c16afe`, `docs/web-sync/sync-2026-12-20.md` those from `166c16afe`
to `123499819` (the web's v3 look is in 1.0.15), and
`docs/web-sync/sync-2026-12-21.md` those from `123499819` to `f3615814f`.

- marketcalls/openalgo#2849 (OpenAlgo web f0aa8904e): RMoney's key login,
  market data session, history, margin, master contract and order updates
  (RMoney, below). RMoney is a saved-keys broker in `GET /api/broker/list`
  and its `/rmoney/callback` takes no `session=` post-back any more. Its
  index rows in the master, and so in `/api/v1/search`, carry
  `instrumenttype` `EQ`, as on the web. A margin request RMoney keeps
  refusing as too fast answers 429 with a sentence that says so.
- marketcalls/openalgo#2829 (OpenAlgo web 486fae864): Zerodha currency and
  commodity feed prices by segment. The desktop already scaled CDS and BCD;
  NCO is new.
- marketcalls/openalgo#2250 (OpenAlgo web f5858122e): an empty Flattrade
  book is told by the whole broker message. Shoonya, Zebu and TradeSmart,
  which share Flattrade's transport, follow the same rule.
- marketcalls/openalgo#2852 (OpenAlgo web dfd839c7f): the Straddle PnL
  Simulator's days to expiry. The desktop's simulator already counted each
  contract to its own cut-off; a test now holds it.

- marketcalls/openalgo#2843 (OpenAlgo web 0535289d2): the CoinDCX broker
  (CoinDCX, below). `coindcx` is in the broker list of `/api/v1` and of the
  WebSocket's `get_supported_brokers`, it answers `broker_type: crypto`,
  and its books, quotes, depth and history answer as the web's do, with
  the differences listed in the sync record (the shared rows' fixed keys,
  and defects not copied: `docs/web-sync/crypto-orders-2026-12-22.md`).
- marketcalls/openalgo#2837 (OpenAlgo web ef8b8f98c) steadies two of the
  web's Telegram tests; the desktop's tests now hold the same bounds,
  including a bot resumed at sign-in under Telegram's flood control.

- marketcalls/openalgo#2789 (OpenAlgo web 7e10b5506), with its test fix
  #2830 (OpenAlgo web e8f98bfda): the Telegram bot keeps trying to reach
  Telegram (Telegram). Not carried: the web's second save of the bot's on
  or off state 30 seconds after a failed one; the desktop refuses a start
  or stop whose state cannot be saved and says so, as before.
- marketcalls/openalgo#2792 (OpenAlgo web a3dc5eef3), its parts outside the
  AI Agent: currency expiry at 12:30 and the gamma flip (Options tools).
  Its market timings fix was already the desktop's: `/api/v1/market/timings`,
  the session windows and Admin > Market Timings already counted from
  midnight IST, whatever time zone the computer's clock is set to; the
  web's cases for it are now desktop tests. Its premium chart log lines
  were never written per bar on the desktop. Its price decimals for
  CRYPTO and GLOBAL_INDEX change only the AI Agent's views, which come in
  1.0.15, as do its seven other fixes.
- marketcalls/openalgo#2813 and #2824 (OpenAlgo web c1d42b8f4, 7693809aa)
  and #2818 (OpenAlgo web 0c641bab6) change the web's own tests and CI;
  the desktop already runs the Nubra margin cases, and the Definedge pace
  that #2818 steadies is tested here on a stopped clock.
- **Telegram bot status** (`/telegram/bot/status` and `bot_status` in
  `/telegram/api/index`) adds `connection`, as on the web: `state`
  (`stopped`, `stopping`, `connecting`, `running`, `retrying`,
  `flood_control` or `token_rejected`), `attempt` (failed attempts to
  reach Telegram since the bot was started) and `retry_in_seconds` (the
  wait to the next attempt while retrying or under flood control, else
  null).
- **Telegram Start Bot** (the page's `/telegram/bot/start` and
  `/api/v1/telegram/start`) answers 500 with "Telegram has not answered
  yet. The bot keeps trying and starts on its own once Telegram answers;
  the Telegram page shows the next attempt." when Telegram does not answer
  within five seconds, where it answered "Bot failed to start within
  timeout" and the bot gave up. The token check before it refuses only a
  token Telegram refuses; a server error or a "too many requests" there no
  longer stops the start.
- **OpenScript schedules**: a strategy that is refused at its scheduled
  start raises an alert on the Health page with the reason, until it
  starts. It was only in the log.
- **Flow's HTTP Request node** also refuses `168.63.129.16`, the address an
  Azure machine reaches its platform at, and the old IPv6 site-local range
  `fec0::/10`. OpenAlgo web sends to both.

### Prices and lot sizes finer than two decimals

Currency contracts tick at 0.0025 and most crypto markets finer still, and
many crypto lots are below one coin. OpenAlgo web rounds in the same places.

- **Modify Order starts from the price you placed.** The Order Book shows
  two decimals, and the form sent those back: changing only the quantity of
  an order at 84.3525 moved it to 84.35, and a coin at 0.0049 to 0. For
  currency and crypto orders the form now reads the order's own price
  first, and says so if it cannot. `/api/v1/orderbook` still rounds, as the
  web's does.
- **The order ticket keeps a price on its tick**: 0.08123 became 0.08 when
  you left the box. It takes a size below one where the lot is a fraction
  (0.005 BTC), and nine chart lots of 0.001 are 0.009, not
  0.009000000000000001.
- **An order OpenAlgo could not confirm is found again** when its price has
  more than two decimals. It was compared with the rounded price, never
  matched, and waited for you on the Health page.
- **`/api/v1/orderstatus`** gives a crypto order's exact size, as
  `/api/v1/orderbook` does, and both give a fractional `filled_quantity`
  where the broker reports one.
- **Search, the option chain and the OI tools** use the exact lot size
  (0.01 BTC, not 1). Gamma Exposure on Bitcoin options was a hundred times
  too large.

### RMoney

- **Sign in with your saved keys** (marketcalls/openalgo#2849). RMoney no
  longer sends you to its website: save the **Interactive App Key**,
  **Interactive Secret Key** and the Market Data keys on Broker
  Configuration, and **Login with RMoney** signs you in with one click.
  Market Data keys from another RMoney account are refused with a message
  that says so. RMoney's old addresses with a port (`:3000`, `:4000`) no
  longer answer; OpenAlgo uses the new ones.
- **One market data session.** RMoney allows one market data session per
  key, and quotes, charts and the live feed used to log each other out.
  They now share one, a new login is made only when RMoney refused the
  current session, and the live feed reconnects with a session renewed
  elsewhere instead of going quiet, also when RMoney refuses the old one as
  the feed connects.
- **Charts** load long ranges quickly (daily history in one request), bars
  sit on the session's grid with no repeated times, a candle RMoney sends
  with a price outside its own range is left out, and trades after the
  close go into the day's last bar. A bar still forming never replaces a
  finished one.
- **Symbols**: calendar spreads no longer take the real future's symbol,
  one row is kept per symbol (the newest listing), a failed download keeps
  your existing symbols, and a failed index list keeps the stored indices.
- **Margin**: requests are spaced about a second apart, as RMoney's margin
  calculator requires, and one refused as too fast is sent again.
- **Order updates** arrive live over RMoney's order stream.

### Zerodha

- **Commodity (NCO) prices** in the live feed are divided by the segment's
  unit, as Kite documents (marketcalls/openalgo#2829); they were 100 times
  too large.

### Flattrade, Shoonya, Zebu and TradeSmart

- **A book that could not be read is no longer shown as empty**
  (marketcalls/openalgo#2250): only the broker's exact "no data" answer
  means an empty order, trade or position book.

### Telegram

- **The bot comes back when Telegram cannot be reached at sign-in**
  (marketcalls/openalgo#2789). A bot you left running starts again when
  you sign in, as before, but it used to try five times over about two and
  a half minutes and then stay stopped until you pressed Start Bot, and a
  server error or a "too many requests" answer from Telegram stopped it at
  once. It now keeps trying for as long as it is on: after 10 seconds, then
  20, 40 and so on, up to every five minutes, or exactly as long as
  Telegram's flood control asks. Stop Bot ends the wait at once.
- **The Telegram Bot page shows the bot reconnecting**: "Reconnecting to
  Telegram. Next attempt in 42 s; Start Bot tries now.", "Telegram asked
  the bot to wait. Next attempt in 37 s.", "Stopping the bot..." or that
  Telegram did not accept the token, and it reads the status again every
  two seconds until the bot runs, stops or is refused. Stop Bot is offered
  while it reconnects.
- **Start Bot tries at once** while the bot waits after a network error,
  on the same bot, so two copies never poll Telegram (Telegram then stops
  answering both). Under flood control it leaves Telegram's wait as it is
  and says how long is left.
- **A token Telegram refuses ends the attempts** and the page says to copy
  it again from BotFather; your choice to keep the bot on is kept for the
  next sign-in.

### CoinDCX

- **CoinDCX is a new broker** (marketcalls/openalgo#2843). Save its API
  key and secret on Broker Configuration and **Login with** signs you in
  with one click; the session stays connected across 03:00 IST, as Delta
  Exchange's does. Symbols are on the `CRYPTO` exchange: spot markets
  (`BTCINR`, `BTCUSDT`), USDT-margined perpetual futures (`BTCUSDFUT`) and
  options (`BTC17DEC2644250CE`). See `docs/prompt/crypto-symbol-format.md`.
- **Orders**: place, modify, cancel, smart orders, Cancel All and Close
  All, with fractional sizes such as `0.001` BTC in live mode. Spot takes
  MARKET and LIMIT, and its modify changes the price only; futures take
  MARKET, LIMIT, SL and SL-M, with the leverage from the Leverage page.
  CoinDCX has no API for option orders, so an option order is refused with
  a note to use the CoinDCX app or website. Close All exits futures
  positions and leaves the coins you hold on spot alone.
- **Orders you can rely on**: an order CoinDCX gave no clear answer to is
  never sent twice; a smart order on spot counts all of a coin you hold,
  under its INR and its USDT market alike; an exit is never refused for a
  leverage setting; a working order stays in the order book past midnight
  and after a restart; a cancelled order shows only what filled; and
  Cancel All tells you when INR or USDT is still held by orders CoinDCX
  does not let OpenAlgo list.
- **Market data**: quotes, depth, multiquotes and charts for spot,
  perpetuals and options (option charts from CoinDCX's mark-price
  candles), and the live feed in LTP, Quote and Depth (5 levels), with
  options on CoinDCX's second stream. Sizes keep their decimals (`0.4`
  BTC on a level is `0.4`).
- **Funds** are in rupees: INR and USDT, on spot and in the futures
  wallet, with USDT valued at the live USDT/INR price.
- **Rate limits**: requests are paced per CoinDCX host, and when CoinDCX
  limits your computer OpenAlgo pauses for 5, 20, then 60 seconds and
  says so instead of retrying into the block. Positions still show then,
  without a last price.
- Analyzer mode (the sandbox) trades CoinDCX's `CRYPTO` symbols like Delta
  Exchange's. A contract settles at its own exchange's time: 13:30 on
  CoinDCX, 17:30 on Delta Exchange (21:30 for XAUT).

### Crypto strategies (CoinDCX and Delta Exchange)

- **A size in lots is refused where a lot is a fraction of a coin.** Such
  a lot counted as one whole coin, so an OpenScript run, a strategy or a
  Flow options node sized at 1 lot of a 0.001 BTC market would have ordered
  1 BTC. The message says to size in units; a script reads the exact lot.
- **Stop finds a crypto run's position** whatever product the exchange
  reports it under, and closes no more than the run's own size.
- **Delta Exchange's working orders stay in the order book past midnight.**

### Options tools

- **Currency options expire at 12:30 on BSE too**
  (marketcalls/openalgo#2792, OpenAlgo web a3dc5eef3). BCD options were
  priced to 15:30 in the Greeks, the option chain and the other option
  tools; like CDS options they now stop at 12:30, the exchanges' currency
  close. Strategy Builder counts a currency leg that OpenAlgo has no expiry
  time for to 12:30, where it counted every such leg to 15:30, and the
  straddle charts count days to expiry to each contract's own cut-off, the
  one its Greeks use (12:30 for currency; 13:30 for CoinDCX, 17:30 for
  Delta Exchange and 21:30 for its XAUT; the close of the day's session for MCX and NCO, otherwise 15:30).
- **No false gamma flip** (marketcalls/openalgo#2792): where every gamma
  rounds to zero, as for strikes far from the price just before expiry,
  Strike Profile showed a flip at the price nearest the underlying. A flip
  is now shown only where total gamma exposure changes sign.

## 1.0.13

OpenAlgo web's changes outside the AI Agent from 8 to 15 December (web
release 2.0.4.2 and the fixes after it), and the market data fixes held
back from 1.0.12. **F&O close:** from 7 December 2026 NFO and BFO trade
until 15:45, and an index future or option stops at 15:30 on its own
expiry day; the market calendar, sandbox mode's expiry settlement,
OpenScript and the option tools now follow both. **Remote MCP:** an AI
client on another computer, or one that reaches OpenAlgo through the
tunnel, can no longer place, change or cancel orders until you turn on the
new switch for it; AI clients on this computer work as before, and an
install that already had Remote MCP on with order placement allowed keeps
it (see Remote MCP). **Options tools:** Greeks, GEX, IV Smile, Vol Surface
and the IV chart price off a checked forward, a commodity option is priced
against its own month's future, IV reads right in the last hour and above
500%, and open interest is counted once. Also: Fyers streams large
watchlists and caps them by your API plan; a Zerodha order can be modified
to MARKET or SL-M; Semi-Auto refuses an order when it cannot tell whether
you must approve it; Select Broker offers Login when your broker has ended
the session; Nubra margins read in rupees and its indices stream again; a
WhatsApp logout is told on your other alert channels; and pages in
analyzer mode use their dark colours. If you run 1.0.12, OpenAlgo offers
this update in the app; choose Update when no live strategy or active
workflow is running. The update moves the stored F&O close and adds the
Remote MCP order switch by itself, after its usual backup. OpenAlgo web's
AI Agent work (chat, bots and engines) comes in 1.0.15; 1.0.14 is OpenAlgo Desktop on your own server.

### Compatibility with OpenAlgo web

This release carries the OpenAlgo web pull requests below; the sections
after this one describe what each changes for you.
`docs/web-sync/sync-2026-12-16.md` lists every web commit from `847a0f9cb`
to `93dd8287f` with what the desktop did with it.

- marketcalls/openalgo#2682 (OpenAlgo web 5a6773b97): Select Broker offers
  Login after a refused Open Dashboard (Orders, sign-in and the API Key
  page). The web's other half, ending the stored session the broker
  refused, is not carried (Known limitations).
- marketcalls/openalgo#2699 (OpenAlgo web 65b0d1567): the API Key page acts
  only on the signed-in account.
- marketcalls/openalgo#2702 (OpenAlgo web e65a8fcb9): Semi-Auto refuses an
  order when the order mode cannot be read.
- marketcalls/openalgo#2706 (OpenAlgo web fe64a4dfb): Zerodha modify to
  MARKET or SL-M (Brokers).
- marketcalls/openalgo#2727 (OpenAlgo web 94f38d88b): the F&O close at 15:45
  and index contracts at 15:30 on their expiry day (Market timings and
  sandbox mode).
- marketcalls/openalgo#2734 (OpenAlgo web 4218aff89): Remote MCP order
  placement off until you turn it on. Its connector approval, sign-in page
  and installer parts are for OpenAlgo web's Remote MCP sign-in, which the
  desktop does not have: AI clients use the tokens you create in OpenAlgo.
- marketcalls/openalgo#2735 (OpenAlgo web 745b24dd0): Fyers streaming,
  50-level depth and GTT (Brokers).
- marketcalls/openalgo#2743 (OpenAlgo web 6d75ab61d): dark styles in
  analyzer mode. The rest of that pull request is AI Agent work, for 1.0.15.
- marketcalls/openalgo#2765, #2766, #2767, #2768, #2769, #2770, #2772,
  #2773, #2774 and #2775 (OpenAlgo web 83c959143 to 436d7e1b7): the options
  tools (Options tools), and #2719 (OpenAlgo web b0110e18f): the web's
  reference values for that maths, as tests.
- marketcalls/openalgo#2781 (OpenAlgo web 81c21be19): the WhatsApp logout
  notice (Alerts). Its Inbox notice comes with the AI Agent in 1.0.15.
- marketcalls/openalgo#2798 (OpenAlgo web e1f14d521) and
  marketcalls/openalgo#2810 (OpenAlgo web 93dd8287f): Nubra (Brokers).
- **`/api/v1/optiongreeks`** counts the real time left to the venue's
  cut-off, with no floor. From the cut-off to the session close it answers
  with the leg's settled values (`days_to_expiry` 0, `time_value` 0,
  `implied_volatility` null, a delta of 1, -1 or 0, the other Greeks 0, and
  a note), where it said the option had expired; after the close it says
  so, as before. IV is solved above
  500%. With under a day left an IV above 500%, and at any time a price at
  or above the no-arbitrage bound, answer with `implied_volatility` null,
  intrinsic Greeks and a note, where the bound was an error. When no
  synthetic future can be worked out, `spot_price` is the underlying's last
  price (on MCX and CDS, the option's own month's future).
- **`/api/v1/multioptiongreeks`** does the same for each leg, and an expired
  leg has `implied_volatility` null and `time_value` 0.
- **`/api/v1/optionchain`** adds `forward_source` (`atm_pair`,
  `atm_pair_unconfirmed`, `strikes_around_atm` or `underlying`; null
  without Greeks), and `forward_price` is the checked forward. On MCX, CDS,
  BCD, NCDEX and NCO the underlying and the ATM are the future the expiry's
  options are written on. A settled leg carries its settled delta and no
  IV, and a leg whose IV is not reported carries `greeks_note`.
- **`/api/v1/syntheticfuture`** adds `forward_source`. An ATM call or put
  with no traded price, and nothing to stand in for it, now answers an
  error carrying `underlying_ltp`, OpenAlgo web's answer, where it was
  priced at zero.
- **MCP:** an order tool refused because order placement is off answers the
  JSON-RPC error `order_placement_off` with `data.reason` and
  `data.retry_safe: false`, as OpenAlgo web does, where it answered an HTTP
  "insufficient scope" refusal; the order tools are left out of
  `tools/list` while placement is off for that client. The
  `openalgo-desktop mcp` command that Claude Desktop starts shows the reason
  as the tool's error text.
- **Semi-Auto and the API Key page:** an order refused because the order
  mode cannot be read answers 503, as on the web, where the desktop
  answered 500. `POST /apikey` and `POST /apikey/mode` take a JSON object
  and need no `user_id`; a `user_id` naming another account is refused and
  changes nothing.
- OpenAlgo web's OAuth client fixes for Remote MCP (#2711, #2712) do not
  apply: the desktop has no client registration or consent page.
- OpenAlgo web's AI Agent work in these days, from
  marketcalls/openalgo#2678 to #2799, is not in this release, nor are the
  75 Agent commits 1.0.12 left out: all of it comes in 1.0.15, not 1.0.13
  as the 1.0.12 notes said.
- **Remote MCP, a difference from OpenAlgo web:** the desktop keeps two
  order switches. Allow order placement covers every AI client, those on
  this computer included; the new Allow order placement through Remote MCP
  is OpenAlgo web's switch and covers only clients on other computers or
  through the tunnel. OpenAlgo web has no clients on its own computer to
  cover.

### Remote MCP

- **Order placement through Remote MCP is off until you turn it on**
  (marketcalls/openalgo#2734, OpenAlgo web 4218aff89). An AI client that
  reaches OpenAlgo from another computer on your network (with Allow
  access from other devices on) or through the built-in ngrok tunnel can
  read quotes, holdings, positions and funds, but cannot place, change or
  cancel an order until you turn on **Allow order placement through Remote
  MCP** in Admin, Remote MCP. Before, Allow order placement, on by
  default, let every AI client trade.
- **AI clients on this computer are unchanged.** Claude Desktop, Claude
  Code and any other client on this computer follow Allow order placement,
  as before.
- **Existing installs:** the update turns the new switch on only where
  Remote MCP was on and Allow order placement was on, since remote clients
  there may be trading now and would stop without a word; OpenAlgo web
  likewise keeps an existing setup that had order placement on. Every
  other install, and every new one, starts with it off. Nothing you saved
  is changed.
- The kill switch now turns this switch off too, with Allow order
  placement, and its dialog names both.
- While order placement is off for a client, the order tools are left out
  of the tools it is offered, and a call to one is refused with a plain
  reason: "Placing, changing and cancelling orders through Remote MCP is
  turned off on this OpenAlgo server, so nothing was sent. The account
  owner can turn it on under Admin > Remote MCP." A client on this
  computer is told the same about Allow order placement, and Claude
  Desktop shows that reason. The MCP audit log records the refusal as
  order placement off.
- Approval of new connectors is on for new installs, as on OpenAlgo web.
  It has no effect on the desktop yet, which has no connector sign-in, and
  the page now says only that.

### Market timings and sandbox mode

- **NFO and BFO close at 15:45** (marketcalls/openalgo#2727, OpenAlgo web
  94f38d88b). The exchanges moved the F&O close from 15:40 to 15:45 on 7
  December 2026. The market calendar starts with 15:45, and the update
  moves a stored NFO or BFO close of 15:40 (or 15:30, from an install
  before August 2026) to 15:45. A close you set yourself in Admin, Market
  Timings stays. NSE and BSE stay at 15:30.
- **An index future or option stops at 15:30 on its own expiry day**
  (NIFTY, BANKNIFTY, FINNIFTY, MIDCPNIFTY, NIFTYNXT50, NIFTYFPI, SENSEX,
  BANKEX and SENSEX50). A stock future or option, on its expiry day too,
  and an index contract on a later expiry trade to 15:45.
- **Sandbox mode settles an expiring contract when its own session ends**:
  an index future or option at 15:30 on its expiry day, a stock one at the
  15:45 close. Every NFO and BFO contract settled at a fixed 15:40. The
  same time applies when the position book settles it, in the square-off
  sweep, and when its open orders are cancelled. An expiry day with no
  session (a holiday) settles the contract the next day, as on OpenAlgo
  web; the next-day setting is unchanged.
- OpenScript: a contract's `today` is its own session, so an expiring
  index contract's day ends at 15:30 and is marked special. `today` also
  reads a holiday's own trading window, and a holiday that does not name
  the exchange, the way OpenAlgo web does.
- The option tools list a stock option's expiry until the 15:45 close on
  its expiry day; an index option's expiry leaves the list at 15:30, as
  before. Every NFO and BFO expiry left the list at 15:30.
- The Market Timings page's About text and the API reference describe the
  new close.
- Sandbox mode, a difference from OpenAlgo web: a contract the symbol
  master does not hold is judged by the underlying its symbol names, and
  when the market calendar cannot be read the usual hours stand in.
  OpenAlgo web gives such a contract the exchange close, and reads an
  unreadable calendar as a closed day, which settles the contract the next
  day.

### Options tools

- **Priced off a checked forward** (marketcalls/openalgo#2765, #2768,
  #2769). Option Chain Greeks, the synthetic future, GEX, IV Smile and Vol
  Surface price off the forward the expiry's ATM call and put imply, and
  that forward is checked against the strikes around it, so one stale or
  wrong ATM price no longer skews every Greek. Each answer says which
  forward it used. An ATM call or put that has not traded is no longer
  read as a price of zero: the synthetic future uses the strikes around it,
  or says it cannot be worked out, and the Greeks API then prices off the
  underlying.
- **A commodity option is priced against its own month's future**
  (marketcalls/openalgo#2767, OpenAlgo web 5ccc893ec). On MCX and CDS,
  every option tool and options order prices an option against the future
  it is written on, the first one that expires on or after it, not the
  near month: the option chain, the option symbol lookup, the synthetic
  future, the Greeks API, Flow, the Option Greeks chart, straddles, Vol
  Surface, Strategy Builder, OI Tracker, OI Profile, the scalping ladder,
  options orders and strategies. A later month's ATM strike and Greeks are now
  right. A multi-leg order on such an exchange no longer prices every leg
  off one future. Vol Surface names each expiry it left out and why, for
  example when no future outlives it.
- **The Option Greeks chart prices each candle off its own forward**
  (marketcalls/openalgo#2770): the one that candle's call and put imply,
  else one carried from an earlier candle, else the underlying. A future
  trading over spot no longer lifts the call's IV and lowers the put's.
  Each point says which forward it used.
- **Expiry day** (marketcalls/openalgo#2766, #2774). Greeks count the real
  time left, down to the last minutes, instead of a fixed floor, so IV no
  longer reads low in the last hour. The cut-off follows the exchange:
  15:30 for NFO and BFO, 12:30 for CDS, 17:30 for crypto options, 21:30 for
  XAUT options, and the close of the day's session in the market calendar
  for MCX and NCO. From the cut-off to the close of the session a leg shows
  its settled values: no time value and no IV, and a delta of 1 (call) or
  -1 (put) for an in-the-money stock option or MCX option on a commodity
  future, which ends as a position in its underlying; index, currency,
  crypto and MCX index options show 0. After the close the option is
  reported as expired. An expired leg in a basket has no time value and no
  IV.
- **IV above 500%** (marketcalls/openalgo#2773) is worked out on the option
  chain, the Greeks API, the Option Greeks chart and Gamma Density, where
  it stopped at 500. With under a day left such an IV comes from a stale
  last price, so it is not shown and a note says why. A price no volatility
  can explain shows its intrinsic Greeks with a note, where it was an
  error.
- **Open interest is counted once in GEX** (marketcalls/openalgo#2768):
  NFO and BFO open interest is already counted in units, and GEX multiplied
  it by the lot size again, so NIFTY and SENSEX gamma exposure read the lot
  size times too large.
- **MCX open interest is read in lots** (marketcalls/openalgo#2775) and
  valued at each contract's price units in GEX, Strike Profile (GEX, DEX
  and the gamma flip), Gamma Density and Max Pain. OI Tracker, OI Range and
  GEX show it as lots.
- **The put-call ratio shows a dash** when no call has open interest, where
  it showed 0 (marketcalls/openalgo#2772), on Option Chain, OI Tracker, OI
  Range, Max Pain and GEX.
- The notes under GEX and IV Smile, which only the desktop shows, say they
  price off the expiry's forward; IV Smile adds a sentence when the
  underlying had to stand in.
- OpenAlgo web's reference values for Black-76, the normal distribution,
  put-call parity, the chain forward, a priced option chain and the expiry
  close are now desktop tests (marketcalls/openalgo#2719). Nothing changes
  for you.

### Brokers

- **Zerodha: an order can be modified to MARKET or SL-M**
  (marketcalls/openalgo#2706, OpenAlgo web fe64a4dfb). Kite refuses a
  market or stop-loss-market order without market protection, and a modify
  into one went without it; it now carries automatic market protection, as
  a new order already did. LIMIT and SL modifies are unchanged.
- **Fyers: a large subscription streams** (marketcalls/openalgo#2735,
  OpenAlgo web 745b24dd0). A subscription of hundreds of symbols went to
  Fyers as one request, which Fyers accepted and then streamed nothing for.
  It now goes in parts of at most 100 symbols, also when the feed
  reconnects and when a symbol's mode changes.
- **Fyers: streaming follows your API plan.** Fyers streams at most 100
  symbols per user on the Standard plan and 5,000 on Prime, all
  connections together; past that it accepted a subscription and streamed
  nothing. OpenAlgo now refuses a symbol over the limit with OpenAlgo web's
  message, which names the plan and how many symbols are in use. Fyers'
  feed has no unsubscribe, so a symbol you let go still counts until the
  feed reconnects, and the message says how many; once nothing is
  subscribed, the feed reconnects at once. Choose your plan on Broker
  Configuration, as for request pacing; a change applies to the next
  subscription.
- **Fyers: 50-level depth** streams 1 symbol on Standard and 5 on Prime.
  Another symbol's 50-level book is served Fyers' 5 levels, and the
  subscription answer says 5.
- **Fyers: a MARKET GTT is sent as a market leg.** Fyers has taken market
  legs in GTT orders since 18 November 2026; a MARKET GTT was sent as a
  price-protected LIMIT. BFO, where Fyers refuses market legs, keeps the
  LIMIT. A leg can be modified from Market back to Limit, and the GTT book
  shows each leg's order type.
- **Nubra** (marketcalls/openalgo#2798, OpenAlgo web e1f14d521;
  marketcalls/openalgo#2810, OpenAlgo web 93dd8287f):
  - **Margins are in rupees.** Nubra states them in paise, and they read
    100 times too large.
  - **NIFTY, SENSEX and the other indices stream again**, under the short
    name Nubra gives them in the symbol master. Nubra refused the display
    name ("Nifty 50") OpenAlgo sent, which also failed every other symbol
    in the same request. Futures, options and MCX contracts stream under
    Nubra's own symbol names.
  - Index quotes show the previous close and the change, where they showed
    0.
  - Feed timestamps are in milliseconds, as on other brokers.
  - History: intraday history leaves out pre-open and after-close candles
    (a candle that spans the open starts at it); futures and options
    history carries open interest; a range before a contract was listed
    returns no candles instead of an error; second candles are fetched a
    day at a time and daily candles in ten-year windows, as Nubra allows;
    and a negative volume reads 0.
  - Symbol download: it fails and keeps your symbols when a segment comes
    back empty; a symbol listed twice takes the newest listing; indices are
    typed EQ, as on OpenAlgo web; only an `-EQ` ending is taken off a name,
    and never when that would duplicate another symbol.
  - Subscribing to a symbol Nubra does not list says "<symbol> is not
    listed on <exchange>".
  - Nubra's session token never reaches the log; OpenAlgo web removed it
    from its logs, and a test now holds that on the desktop.
  - Already how the desktop worked: an unsubscribe drops the symbol's
    cached ticks, and the reconnect count starts again after a connection
    that came up (marketcalls/openalgo#2810).

### Orders, sign-in and the API Key page

- **Semi-Auto sends nothing when OpenAlgo cannot read the order mode**
  (marketcalls/openalgo#2702, OpenAlgo web e65a8fcb9). An order from a
  program using your API key, or a modify, cancel, cancel all, close
  position or GTT change outside analyzer mode, is refused when OpenAlgo
  cannot tell whether the account is in Auto or Semi-Auto mode: "OpenAlgo
  could not read whether this account needs your approval for orders, so
  nothing was sent. Try again in a moment." Nothing goes to the broker or
  to the Action Center, and the refused changes are written to the order
  log. Before, a stored mode that was neither Auto nor Semi-Auto, or none
  at all, counted as Auto and the order went to the broker; only a
  database error refused it. Orders you place in the app are not affected.
- Switching analyzer mode through the API on a Semi-Auto account answers
  OpenAlgo web's new message, and is refused the same way when the mode
  cannot be read. The app's own analyzer switch is not affected.
- **API Key page** (marketcalls/openalgo#2699, OpenAlgo web 65b0d1567):
  Regenerate and the Auto / Semi-Auto switch act only on the account you
  are signed in to, and send OpenAlgo web's new request; a request naming
  another account is refused and changes nothing.
- **Select Broker offers Login after a refused Open Dashboard**
  (marketcalls/openalgo#2682, OpenAlgo web 5a6773b97). When a broker ended
  your session during the day while OpenAlgo still held it, Select Broker
  listed the broker as active and offered only Open Dashboard, which led to
  a dashboard of broker errors and no way to log in again short of logging
  out of OpenAlgo. Open Dashboard now checks the session first; if the
  broker refuses it, the card says why and offers Login with your broker.

### Alerts

- **A WhatsApp logout is told on your other channels**
  (marketcalls/openalgo#2781, OpenAlgo web 81c21be19). If WhatsApp logs out
  the linked device OpenAlgo sends from, WhatsApp alerts and bot chats
  stop. OpenAlgo now tells you once on Telegram, Slack and Discord,
  whichever are on, whatever alert groups you ticked, with the link to pair
  again; never on WhatsApp itself. It tells you again only after you pair
  again or unlink. Telegram needs the bot running and your account linked
  with notifications on, as for other alerts. The link uses your Host
  Server address only while the tunnel is allowed.
- The user guide's WhatsApp section explains India's SIM binding rule from
  1 January 2027: keep the paired number's SIM in the phone WhatsApp runs
  on.

### Analyzer mode

- **Pages in analyzer mode use their dark colours**
  (marketcalls/openalgo#2743, OpenAlgo web 6d75ab61d). Analyzer mode has
  its own dark background, and the app's dark styles did not apply on it,
  so pages used their light-mode colours there and some text was hard to
  read.

### Live market data

Fixes left over from 1.0.12, held back then for review and a long test
run.

- **Signing in to your broker again no longer leaves an instrument
  streaming that nothing is watching.** A strategy, scalping stop, sandbox
  order, Flow trigger or market data feed client (port 8765) that renewed
  its subscription while the old broker session was being closed could
  leave the broker streaming that instrument for nobody until the next
  sign-in.
- **Quitting OpenAlgo waits, up to 10 seconds, for database work still
  running**, so nothing keeps working on your data after the app has
  closed.

### Dependencies

- css-what 8.1.0, for a Dependabot alert: before 8.1.0 it passed raw CSS
  delimiters through in selectors. It is used only when the app's pages are
  built, by the SVG optimiser, and does not ship in the app.
- Tauri 2.13 comes in 1.0.15, as its own change tested on Linux, not in
  this release.

### Known limitations

- **Not checked with a live account:** the broker changes above (Zerodha's
  modify; Fyers' request parts, plan limits, 50-level depth and market GTT
  legs; Nubra's index names, previous close, margins and timestamps) follow
  OpenAlgo web and pass tests with recorded broker replies, but none was
  tried with a broker account before the release.
- **Remote MCP** through a real tunnel or from another computer was not
  tried; tests stand in for both.
- The WhatsApp logout notice was not tried with a real WhatsApp logout or
  delivered to real Telegram, Slack or Discord accounts; tests stand in.
- Analyzer mode's dark colours were checked in the built styles and by
  tests, not by eye in the app's window.
- The options changes are checked against hand-worked numbers and
  OpenAlgo web's reference values, not live MCX quotes.
- **Select Broker:** when the broker refuses a session, OpenAlgo offers
  Login but does not end the stored session itself; OpenAlgo web ends it
  when the broker refuses it. Signing in again replaces it.
- **Nubra:** the margin answer does not carry the order's charges
  (`total_charges`), which OpenAlgo web's does.
- **Fyers:** two subscriptions racing for the plan's last 50-level place
  can both be told 50 while one is served 5 levels; the data itself
  carries the levels streamed.
- Switching analyzer mode through the API on a Semi-Auto account is not
  written to the analyzer log; OpenAlgo web writes it.

## 1.0.12

OpenAlgo web's fixes outside the Agent from 3 to 8 December: web release
2.0.4.1, and after it the number formats on the options tools and Strategy
Builder and the `/device` code boxes; a native
installer for Windows 11 on ARM PCs; and dependency and security updates.
**Windows on ARM PCs** (such as Snapdragon laptops) get their own
ARM64 app, which runs without Windows' x64 emulation. An installed app
updates to the build for the processor it was built for, so a copy of the
x64 app you already run there stays x64 until you install the ARM64 setup
once (see Windows on ARM); on an x64 PC nothing changes. **Security:** one
crafted request to OpenAlgo's API (`/api/v1`) or MCP server (`/mcp`) could
stop OpenAlgo before its key was checked; this release closes that, so
update soon. **HDFC Sky users:**
10-minute, 30-minute and hourly bars now start at the session open, 09:15
IST, so they differ from bars stored before. Also: fired chart alerts reach
the alert log and Clear works; the options tools and Strategy Builder write
numbers the Indian way; strike offsets reach 50 strikes either side of ATM
in `/strategy`, Flow and the scalping terminal; HDFC Sky orders can be
modified to MARKET and SL-M; Delta Exchange perpetuals appear in the F&O
search; the `/device` page takes codes in boxes; and a TOTP or Samco login
whose session cannot be loaded says so. If you run 1.0.11, OpenAlgo offers
this update in the app; choose Update when no live strategy or active
workflow is running. OpenAlgo web's Agent work (chat, bots and engines)
comes in 1.0.13.

### Windows on ARM

- **New: a native installer for Windows 11 on ARM**, the release file ending
  in `_arm64-setup.exe`. Until now an ARM PC ran the x64 app under Windows'
  x64 emulation, which works but is slower; the ARM64 app runs natively.
  Every change is built, tested and installed on GitHub's Windows 11 ARM
  machines before a release, as the x64 app is.
- **Which one you have:** open Settings > System > About and read "System
  type". "ARM-based processor": take the `_arm64-setup.exe`. "x64-based
  processor": take the `_x64-setup.exe`, as before. The ARM64 app does not
  run on an x64 PC; if Windows says "This app can't run on your PC", run the
  `_x64-setup.exe`, and if it offers to uninstall the old copy first, leave
  **Delete the application data** unticked: your account and data stay.
- **Updates:** an installed app updates to the build for the processor it
  was built for, whatever the PC: the ARM64 app updates to the next ARM64
  app, the x64 app to the next x64 app. So a copy of the x64 app on an ARM
  PC stays x64 until you install the ARM64 setup once: quit OpenAlgo, run the
  `_arm64-setup.exe`, and if it offers to uninstall the old copy first,
  leave **Delete the application data** unticked. Your account, settings
  and data in `%APPDATA%\com.openalgo.desktop` stay, and from then on the
  ARM64 app updates itself.
- **x64 PCs:** nothing changes. The `_x64-setup.exe` and its updates are the
  same as before.
- Windows 10 on ARM is not tested: only the ARM64 app can run there, and it
  needs WebView2 installed.

### Compatibility with OpenAlgo web

This release carries the OpenAlgo web pull requests below, or already did
what they ask (#2644, #2650); the sections after this one describe what
each changes for you.
`docs/web-sync/sync-2026-12-08.md` lists every web commit from `1c88438ec`
to `847a0f9cb` with what the desktop did with it.

- marketcalls/openalgo#2640 (OpenAlgo web c3fcb78d3): plainly fake API keys
  in the chart sync tests (Security).
- marketcalls/openalgo#2641 (OpenAlgo web 7ef0b911e): GTT cancel and modify
  refuse a body that is not a JSON object (below). The desktop's strategy
  book already refused to open after a failed migration; the web's other
  parts are for PostgreSQL and for a server with several users.
- marketcalls/openalgo#2642 (OpenAlgo web 7ee505db0): Delta Exchange,
  Upstox and AliceBlue (Brokers).
- marketcalls/openalgo#2644 (OpenAlgo web 7f36684c1): the Agent's per-order
  limits on a modify and a smart order. The desktop has checked both since
  1.0.4.
- marketcalls/openalgo#2646 (OpenAlgo web 504d150bc): the alert log,
  `{{volume}}` and custom indicator reloads (Charts and alerts), and the
  login session message (Brokers). Its Docker, installer and server upgrade
  fixes are for web servers.
- marketcalls/openalgo#2647 (OpenAlgo web a9f38e441): HDFC Sky, TradeSmart,
  Zebu and the other Noren brokers (Brokers).
- marketcalls/openalgo#2650 (OpenAlgo web acd6691fd): OpenScript's run side
  and closed-bar replay, which the desktop already did (Strategies, Flow and
  OpenScript). Its portfolio tools are not on the desktop.
- marketcalls/openalgo#2652 (OpenAlgo web 8cc45926d): the chart indicator
  and OpenScript skills.
- marketcalls/openalgo#2653 (OpenAlgo web d87f0df15): the Flow builder
  skill.
- marketcalls/openalgo#2654 (OpenAlgo web 3024f59b6): strike offsets to 50
  either side of ATM.
- marketcalls/openalgo#2658 (OpenAlgo web e21b0976c) and
  marketcalls/openalgo#2666 (OpenAlgo web a087f5390): Indian number formats
  on the options tools and Strategy Builder.
- marketcalls/openalgo#2679 (OpenAlgo web e14bc0d24): the `/device` code
  boxes.
- **`/api/v1/cancelgttorder` and `/api/v1/modifygttorder` answer a JSON
  array, string or number with 400** and `{"status": "error", "message":
  "Send the request as a JSON object."}`, in Live and analyzer mode, before
  anything is checked or sent; they answered 500
  (marketcalls/openalgo#2641). A body OpenAlgo web reads as empty (`null`,
  `false`, `0`, `""`, `[]`) still gets the usual validation error, and
  `placegttorder` is unchanged, as on the web.
- The six broker fixes OpenAlgo web made on 3 and 4 December
  (marketcalls/openalgo#2506, #2511, #2548, #2557, #2568, #2570) were
  already in 1.0.11.
- OpenAlgo web's Agent work in the same days, from
  marketcalls/openalgo#2567 to #2677 (chat, bots and engines), is not in
  this release, apart from #2644, which the desktop has had since 1.0.4:
  1.0.13 carries the rest, not 1.0.12 as the 1.0.11 notes said.
- **MCP, a difference from OpenAlgo web:** OpenAlgo's MCP server offers an
  AI app tools only. Asked for a list of resources, resource templates or
  prompts, the `openalgo-desktop mcp` command that Claude Desktop and other
  AI apps start now answers "method not found", as the `/mcp` address
  already did; OpenAlgo web's MCP server answers with empty lists. This
  comes with the rmcp 3.12 update (Dependencies). The tools are unchanged.

### Brokers

- **HDFC Sky: 10-minute, 30-minute and hourly bars start at the session
  open** (marketcalls/openalgo#2647, OpenAlgo web a9f38e441). They were cut
  on the UTC clock, so NSE bars started at 09:10, 09:00 and 08:30 IST; they
  now run from 09:15 IST, and from 09:00 for MCX and currency. Bars stored
  before the update keep their old start times.
- HDFC Sky: an order can be modified to MARKET or SL-M. The modify now goes
  out price-protected, as a new order does (a MARKET as a LIMIT just past
  the last price, an SL-M as an SL off its trigger); HDFC Sky refused the
  plain type (marketcalls/openalgo#2647).
- TradeSmart: the margin calculator says "TradeSmart did not return the
  margin for this order. Try again." when TradeSmart's answer carries no
  figure, where it priced the order at 0 and a basket could show no margin
  needed (marketcalls/openalgo#2647). Shoonya, Flattrade and Zebu read a
  missing figure as 0, as on OpenAlgo web.
- Shoonya, Flattrade, TradeSmart and Zebu refuse a saved API key with
  nothing after `:::` before opening the broker's page: "Your <broker> API
  key is incomplete: the part after ::: is empty. Enter the full key on the
  Broker Configuration page." Zebu answered such a sign-in with an error
  page (marketcalls/openalgo#2647; OpenAlgo web checks Zebu only). A key
  without `:::` is read as before.
- Delta Exchange: perpetual futures (BTCUSDFUT, ETHUSDFUT) appear in the F&O
  search and the underlyings list under their coin, BTC or ETH; they were
  left out (marketcalls/openalgo#2642, OpenAlgo web 7ee505db0).
- Upstox: a holding Upstox sends without an average price stays out of the
  portfolio's total P&L and P&L %; it still counts in the total value, and
  its own row still shows its P&L. That P&L was added to the total against
  no invested value, which inflated both (marketcalls/openalgo#2642).
- **A broker login that cannot load its session says so**
  (marketcalls/openalgo#2646, OpenAlgo web 504d150bc). After the broker
  accepted a login on a TOTP card, the page went on even when OpenAlgo
  could not read the session, so order tickets and live quotes stayed
  disabled with nothing saying why. It now stays and says "Signed in, but
  OpenAlgo could not load the session, so orders stay disabled. Reload the
  page to finish." The troubleshooting guide explains it. Samco's login
  card had the same defect and is fixed the same way; OpenAlgo web's
  still has it.
- Already how the desktop worked, and now held by tests: HDFC Sky's order
  book when one of its two lists cannot be read or both are empty, Close All
  naming each refused square-off, a failed master contract download keeping
  your symbols, and the daily candle picked by its date; TradeSmart refusing
  an order its answer marks Not_Ok, keeping the old master contract when a
  file fails, and never putting a pasted token in an address; AliceBlue
  refusing an unknown symbol before it reaches the feed; Upstox reading a
  missing holding price as 0 (marketcalls/openalgo#2647, #2642).
- Not needed on the desktop: the Flattrade, IIFL and Samco feed reconnect
  fixes (marketcalls/openalgo#2642) are for the Python libraries OpenAlgo
  web uses, and the desktop's feed session runs its own reconnects; Zebu's
  crash on a malformed key was a Python one.
- HDFC Sky, a difference from OpenAlgo web: when one list of the order book
  answers that the session expired, the whole read fails and OpenAlgo asks
  you to sign in again, rather than show the other list alone.

### Options tools and Strategy Builder

- **Numbers in the Indian way on the options tools**: OI Tracker, OI Range,
  GEX Dashboard, Max Pain, IV Smile, Gamma Density, Option Greeks and Strike
  Profile (marketcalls/openalgo#2658, OpenAlgo web e21b0976c). Spot and
  strikes are grouped (25,752.80 and 1,00,000, where they read 25752.8 and
  100000), implied volatility has two decimals everywhere (31.70% beside
  36.28%), OI and GEX totals read in lakh and crore (4.4L, 1.5Cr), chart
  axes and hover labels are grouped the same way (no more 150k), and OI
  Range and Gamma Density show the update time with its date in IST (07 Dec
  2026, 10:15) rather than in your computer's clock and format.
- **Strategy Builder** writes spot, futures, basis and lot size in its
  header, the net Greeks in its Greeks tab and the payoff chart's axes and
  spot label the same way (marketcalls/openalgo#2666, OpenAlgo web
  a087f5390). The web's Portfolio Backtester, SIP Backtester and Portfolio
  Analyzer changes in that pull request do not apply: the desktop has no
  such pages.
- Gamma Density's assumed-IV notice, which only the desktop shows, now says
  "an assumed 15.00% IV", the same figure as the ATM IV card beside it.

### Charts and alerts

- **Fired chart alerts are written to the alert log, and Clear on the log
  works** (marketcalls/openalgo#2646, OpenAlgo web 504d150bc). Both requests
  went without the security token (CSRF) the server asks for, so it refused
  every fired alert before it reached the log, and Clear always failed.
- In a live alert on a Renko, Kagi or other transformed chart,
  `{{volume}}` shows the volume of the bar that fired it. It showed the
  previous total, or stayed `{{volume}}` for a newly formed bar
  (marketcalls/openalgo#2646).
- A custom chart indicator saved twice within one second now reloads on
  the chart. The second save kept the module's old address, so the chart
  went on running the old code (marketcalls/openalgo#2646).
- Chart indicator skill (the guide and validator for writing your own
  indicators): OpenAlgo web's corrections for openalgo-charts 2.7.5 and its
  stricter checks. Table cells must be `{ text }` objects (the session VWAP
  example drew no table before), a fill may name a calc column, `levels`
  gets the full context, and a source input that defaults to volume is
  warned, since the `/trading` source list has no volume
  (marketcalls/openalgo#2652, OpenAlgo web 8cc45926d).

### Strategies, Flow and OpenScript

- **Strike offsets from ITM50 to OTM50 in `/strategy`**
  (marketcalls/openalgo#2654, OpenAlgo web 3024f59b6). A leg's offset from
  ATM stopped at ITM5 and OTM5; the wizard, its checks and the symbol
  lookup now reach 50 strikes either side, the range the options order API
  takes. The list is in chain order (ITM50 to ITM1, ATM, OTM1 to OTM50) and
  opens on ATM. An offset written with a leading zero, such as OTM05, is now
  refused, as the options order API refuses it.
- Flow's strike offset list and its strike picker reach 50 strikes either
  side of ATM; they stopped at 25 (marketcalls/openalgo#2654).
- **The scalping terminal's Call and Put strike lists reach 50 strikes
  either side of ATM**, where they showed 10, and load without asking your
  broker for a quote of every strike; prices come from the live feed as
  before (marketcalls/openalgo#2654, with OpenAlgo web db516b847 of June,
  which the desktop had not carried).
- OpenScript: OpenAlgo web now checks where an exit or a Stop's close goes
  when analyzer mode was switched during a run, and replays a newest bar
  the clock has already closed (marketcalls/openalgo#2650, OpenAlgo web
  acd6691fd). The desktop already did both: a run's side, Live or sandbox,
  is fixed when it starts, so its exits and Stop's close reach the side
  that holds the position. Tests now hold both; nothing changes for you.
- Flow builder skill (what the Agent reads to write a workflow, and the
  workflow check): the node reference is OpenAlgo web's latest, with
  conditionally required fields, option leg keys, gate `inputCount` and
  branch handles. The check upgrades an older export the way the importer
  does and prints MIGRATED lines, and an explicit `expiryDate` on an options
  order is no longer flagged as read by nothing (marketcalls/openalgo#2653,
  OpenAlgo web d87f0df15).
- OpenScript skill: OpenAlgo web's corrections for the openalgo-script
  0.9.0 compiler: a malformed `session.isIn` window compiles and never
  holds, `print(value)` is the logging call, and the `pos.*` names that
  exist. The pages now say what a live run on the desktop does: it stops at
  a bar that calls `exit` or `order.bracket`, and does not send a quantity
  counted in cash or as a share of equity (marketcalls/openalgo#2652).
  `validate.mjs --install` now writes the way the app's save does: the same
  size limits, a `.bak` of a replaced source, and no new source left beside
  the old program when an install fails part way.

### Device sign-in

- **The `/device` page takes codes in boxes** (marketcalls/openalgo#2679,
  OpenAlgo web e14bc0d24): the code your phone or TV shows in eight boxes,
  two groups of four with a dash drawn between, and the authenticator code,
  when the approval asks for one, in six digit boxes. Typing, Backspace, a
  phone's one-time-code autofill and screen readers work as in any text
  field (held by automated tests, not yet tried on a phone). A whole code
  pasted, with or without its dash, now replaces what
  the boxes held instead of adding to it. The boxes keep only the letters a
  code uses (the digits, for the authenticator code), and no more than the
  code has: pasted text with more code letters than that keeps its first
  eight, as on OpenAlgo web, so paste the code alone. The boxes shrink to
  fit a narrow phone; the labels are unchanged.

### Security

- **serde_json is updated to 1.0.157 for RUSTSEC-2026-0650, which affected
  the app.** With the version before, one request carrying very deeply
  nested JSON, under the 1 MB body limit, could stop OpenAlgo, because these
  requests are read before their key is checked: every `/api/v1` call,
  `/api/v1/strategy` included (the API key travels in the body), an
  `/api/v1` call carrying a mobile or TV app's sign-in token, and a call to
  the MCP server at `/mcp`. Anyone who could reach OpenAlgo could send it:
  a program on this computer; your network, if Allow access from other
  devices is on; the internet, through the built-in ngrok tunnel, if it is
  on. A new test sends such a body, with no valid key, to each of the four:
  with the old serde_json the test's stack overflowed at the first request,
  and with 1.0.157 each one is refused. It was not tried against an
  installed app.
- RUSTSEC-2026-0649, in the same serde_json release, does not affect the
  app: it needs code that reads a raw JSON value, which OpenAlgo does not
  have.
- The chart sync tests no longer use a random-looking API key copied from
  OpenAlgo web's tests; they use plainly fake ones
  (marketcalls/openalgo#2640). The old value stays in the project's history
  from 91cca4015; any OpenAlgo instance that ever issued it should generate
  a new key.
- With these updates, cargo-deny and cargo-audit find no vulnerability in
  the app's Rust libraries, and npm audit finds none in its page libraries.

### Dependencies

- Rust libraries: 14 minor and patch updates (desktop pull request #245),
  among them hyper 1.13, h2 0.4.21 and rmcp 3.12 (the MCP server). With
  rmcp 3.12 the `openalgo-desktop mcp` command answers "method not found"
  to a request for resources or prompts (Compatibility with OpenAlgo web);
  the app's MCP tests pass with it.
- Tauri, the framework the app's window is built on: 2.12.7, with
  tauri-plugin-shell 2.6.0, tauri-plugin-dialog 2.8.4 and
  tauri-plugin-updater 2.14.1 (#237).
- The app's page libraries: 12 updates (#244), among them React Query
  5.108, React Flow (Flow's canvas) 12.12, axios 1.21, Tailwind CSS 4.3.5
  and zustand 5.1; and 14 build and test tools (#246), among them Vite 8.4,
  Biome 2.6.9 and Playwright 1.65. `@tauri-apps/api` and `@tauri-apps/cli`
  stay on 2.12 to match Tauri.
- Tauri 2.13 is not taken yet: it replaces the Linux window components the
  app's voice settings are built on, so it comes later as its own change,
  tested on Linux. Until then Dependabot no longer proposes
  `@tauri-apps/api` and `@tauri-apps/cli` 2.13.

### Known limitations

- **Not checked with a live account:** the broker changes above (HDFC
  Sky's bars and modify, TradeSmart's margin, the Noren sign-in check,
  Delta Exchange perpetuals and Upstox's totals; marketcalls/openalgo#2647
  and #2642) follow OpenAlgo web and pass tests with recorded broker
  replies, but none was tried with a broker account before the release.
- **Windows on ARM:** the ARM64 app is built, tested and installed on
  GitHub's Windows 11 ARM machines, but was not tried on an ARM PC before
  the release. Installing it over an x64 copy, and the "This app can't run
  on your PC" message on an x64 PC, are what Windows and the installer are
  expected to do and have not been seen yet. The ARM64 app's in-app update
  is covered by tests but is first used for the next release. Windows 10 on
  ARM is not tested.
- **OpenScript live runs:** a strategy that calls `exit` or
  `order.bracket` is stopped at that bar, and a position it holds stays
  open without the stop it asked for; OpenAlgo web refuses such a strategy
  at Start. A quantity counted in cash or as a share of equity is not sent,
  and the run goes on. `print` output is not shown anywhere on the desktop
  yet. The newest daily bar counts as closed 24 hours after it opens;
  OpenAlgo web counts it closed only when the next bar arrives.
- `/api/v1/placegttorder` answers a JSON array body with 500 "Internal
  Server Error", where OpenAlgo web answers 500 "An unexpected error
  occurred"; OpenAlgo web changed only cancel and modify, and so did the
  desktop.

## 1.0.11

OpenAlgo web's work of 27 November to 2 December, and six broker fixes from
the days after. **Device sign-in:** the OpenAlgo mobile and TV apps can sign
in to OpenAlgo Desktop with a short code instead of your API key. It is off
until you turn it on in Admin, Device sign-in; the guide is
docs/user/device-sign-in.md. **Chart sync:** the chart setup you keep on
`/trading` (studies and their settings, chart settings, drawings and
OpenScript studies) is saved in OpenAlgo, and a signed-in app with the Charts
permission reads it and your watchlists. **Angel One users:** options whose
strike has a decimal part change symbol at the next master contract download;
sandbox rows and strategy legs move to the new symbol by themselves, other
saved places do not (see Brokers). Also: IndMoney trades MCX, places GTT
orders and streams again; Zerodha quotes carry the exchange's trade time,
fills are kept, the GTT book shows what each leg did, and funds show Kite's
live cash; Kotak shows the cash you can trade with and finds an order whose
reply was lost; a Fyers master download with an empty segment keeps your
symbols; TradeSmart charts load at every interval; a stop-loss order waiting
for its trigger can be modified and cancelled; and security fixes in the
libraries the app uses. If you run 1.0.10, OpenAlgo offers this update in the
app; choose Update when no live strategy or active workflow is running. The
update adds the device sign-in and chart sync tables by itself, after its
usual backup.

### Device sign-in: the mobile and TV apps

- **The OpenAlgo mobile and TV apps sign in with a code**
  (marketcalls/openalgo#2526 and #2527, OpenAlgo web 2d9f2fc1a and
  975270160). The app shows a code; you approve it on the `/device` page while
  signed in to OpenAlgo and tick what the device may do: market data, account,
  trading (never ticked for you) and charts. The device never sees your API
  key, which keeps working as before for every other client.
- Turn it on in **Admin, Device sign-in**; it is off after the update. **Allow
  devices to trade** decides whether Trading can be offered at all.
- **Connected devices** (`/devices`, in the profile menu) lists every signed-in
  device and signs one or all of them out at once. A password change signs
  every device out; the daily broker logout and a new API key do not.
- A phone or TV on your network reaches OpenAlgo with **Allow access from
  other devices** on in Server Settings. Through the built-in ngrok tunnel a
  device can sign in and use the API, but not the live feed.
- Signed-in devices use `/api/v1` and the live feed with their own token, held
  to the permissions you ticked, with the same requests and replies as
  OpenAlgo web.

### Chart sync

- **`/trading` saves its chart setup in OpenAlgo** (marketcalls/openalgo#2526,
  OpenAlgo web 2d9f2fc1a): studies and their settings, chart settings,
  drawings and OpenScript studies, so they come back on the next start.
- A signed-in app with the Charts permission reads that setup and your
  watchlists, read only (marketcalls/openalgo#2531, OpenAlgo web 66c9fb502).

### Brokers

- **Angel One: options whose strike has a decimal part carry the strike as
  written** (marketcalls/openalgo#2515, OpenAlgo web 00cc90076). EURUSD
  1.05 is EURUSD29DEC261.05CE, where it read EURUSD29DEC2615CE, so an order
  for the right name found nothing; a currency, MCX or BSE option with a
  strike such as 1.025 or 100.05 changes the same way, and no other symbol
  does. At the next master contract download the sandbox's orders,
  trades, positions, holdings and GTTs and the strategy book's legs saved
  under the old form move to the new symbol, so they can still be closed
  (OpenAlgo web moves nothing). Replace the old form yourself in scalping
  stops, Strategy module legs and OpenScript deployments, Action Center
  queued orders, Chartink mappings, the `/trading` watchlists, chart
  alerts, Flow nodes and Historify.
- Angel One currency (CDS) contracts have their real tick size: 0.0025 for
  the rupee pairs and the interest-rate contracts, 0.0001 for EURUSD and
  GBPUSD and 0.01 for USDJPY, where they read 250, 10 and 1000
  (marketcalls/openalgo#2515), in symbol search and `/api/v1/symbol` too.
- A master contract download that brings no usable rows says that your
  existing symbols were kept and asks you to try again
  (marketcalls/openalgo#2515). As before, a download that fails on any
  broker keeps the symbols you had and shows an error status; OpenAlgo web
  now does the same.
- Fyers: a master contract download in which one segment's file came back
  empty or unreadable is refused and your existing symbols are kept; it
  used to install a master without that segment (NSE stocks, say)
  (marketcalls/openalgo#2516). A token an earlier segment already listed is
  no longer listed twice.
- Kotak: an order whose reply was lost on the way back (the connection
  dropped after it was sent) is looked up in Kotak's order book by its own
  tag for two seconds (marketcalls/openalgo#2552). When Kotak shows it, it
  is reported placed with Kotak's order number; otherwise it stays
  unconfirmed, is never sent again, and is settled from the order book by
  that tag. A square-off goes on with the other positions after such an
  order, as before.

- **Zerodha quotes carry the exchange's trade time and open interest**
  (marketcalls/openalgo#2534, OpenAlgo web 33ef372bf). A Quote
  subscription streams Kite's full packet, so its frames carry the last
  trade time as `ltt`, the open interest and `exchange_timestamp`; Kite's
  quote packet carries none of them. `exchange_timestamp` is in epoch
  milliseconds (it was seconds), an LTP frame cut from a Quote or Depth
  tick carries its `ltt`, and a packet without a time (Kite's LTP packet,
  an index quote) no longer gets the time it arrived as its `ltt`.
- **IndMoney index symbols, shares that share a name with a debenture, and
  tick sizes** (marketcalls/openalgo#2529, OpenAlgo web c4d0642e3). After
  the next master contract download every IndMoney index has its OpenAlgo
  symbol (all 43 NSE and 47 of 49 BSE indices are on the canonical list):
  "Nifty Private Bank" is now NIFTYPVTBANK, "S&P BSE 500" BSE500, and an
  index is EQ on NSE_INDEX or BSE_INDEX. A watchlist, alert, chart or
  strategy saved under an old index name needs the new one. MOTHERSON and
  ELECTCAST resolve to the share again (they quoted and ordered a debenture
  and a warrant listed under the same name, which are now MOTHERSON-D1 and
  ELECTCAST-W1). Tick sizes were stored 100 times too large, so a stop-loss
  market order's protective limit rounded to the wrong step. The MCX
  instrument list is downloaded too (CRUDEOIL18DEC26FUT,
  CRUDEOIL15JAN2711850PE).
- **IndMoney trades MCX** (marketcalls/openalgo#2529, OpenAlgo web
  c4d0642e3). Orders, the order, trade and position books, margin and
  quotes cover MCX futures and options: an MCX market order goes to
  INDstocks as a market order (it prices it to the tick), commodity orders
  are DAY only, and stop-loss orders are taken on NSE, NFO and MCX. A
  stop-loss or target leg (an order number starting GTT-) of a derivative
  or commodity order is now modified and cancelled in its own segment; it
  was sent as equity and refused. The option chain shows bid and ask from
  IndMoney's full quote; it showed 0 on every strike. Sign-in with TOTP
  uses INDstocks' new token address, api.indmoney.com.
- **IndMoney GTT orders** (marketcalls/openalgo#2529, OpenAlgo web
  c4d0642e3). A single GTT on NSE, NFO or MCX is placed as an INDstocks
  trigger order and listed, modified and cancelled from the GTT page and
  `/api/v1`, together with the stop-loss and target legs of your entry
  orders. IndMoney has no stand-alone two-leg GTT, so an OCO GTT is
  refused with that reason.
- **IndMoney streams the option chain, MCX and quotes again**
  (marketcalls/openalgo#2529, OpenAlgo web c4d0642e3). A Depth
  subscription is served from IndMoney's quote stream, with the quote's
  prices and no order book (IndMoney streams none), so the option chain
  streams instead of waiting for its 30-second refresh; it was refused.
  Quote subscribers get a price again: IndMoney's live quote packet names
  the last price `close` and the previous close `prev_close`, and the
  desktop published nothing for it. MCX streams. The WebSocket feed no
  longer sends IndMoney's `oi_change`, as OpenAlgo web stopped sending it.
  Order updates read IndMoney's documented status codes, a partial fill
  among them (filled quantity worked out from the lots filled).

- Kotak funds show the cash you can trade with as available cash: a deposit
  made today counts at once, and the figure drops when an order blocks margin
  and comes back when it is released, as the Kotak app's Available does.
  Pledged-share margin stays under collateral (marketcalls/openalgo#2557,
  OpenAlgo web 81ca004a3).
- Zerodha order book and order status rows carry `filled_quantity`, the
  quantity Zerodha confirms as filled, so a cancelled order that filled in
  part shows how much filled without reading your positions. MCX quantities
  are in units, as everywhere else in OpenAlgo; a row Zerodha sends without
  a usable count leaves the field out rather than showing 0
  (marketcalls/openalgo#2506, OpenAlgo web c97b60188).
- Zerodha's GTT book ties a GTT to what it did. Each leg of a GTT that fired
  carries `triggered_order_id`, the order Zerodha placed for it, so you can
  follow its fill; a leg whose order Zerodha could not place carries
  Zerodha's `rejection_reason` instead, and the position it protected is no
  longer protected. With `"status": "all"`, the book also lists the GTTs you
  cancelled through OpenAlgo in the last 18 hours, as Zerodha reports them
  (`deleted`); they leave the list when you log out or the session ends
  (marketcalls/openalgo#2511, OpenAlgo web c60b2f21b).
- Zerodha funds show Kite's available cash, the figure on Kite's Funds page:
  it drops as an order blocks margin and comes back when the margin is
  released. OpenAlgo showed the day's opening cash plus pay-in, which never
  moved with margin use (marketcalls/openalgo#2548, OpenAlgo web dfe685ecb).
- TradeSmart charts load on `/trading` at every interval again. TradeSmart
  sends some bars of the closing session with a negative volume, and a bar
  can come without a price; the chart refused the whole history over one
  such bar. A negative volume now reads 0, a bar without a price is left
  out, and a bar's high and low always cover its open and close
  (marketcalls/openalgo#2568, OpenAlgo web e3488c2a2).
- TradeSmart 2m, 45m, 3h and 4h charts load for NSE, BSE, BFO and CDS.
  TradeSmart sends bars outside the session (pre-open minutes on Muhurat, a
  BSE bar before the open, a CDS bar at 15:30, BFO minutes at 09:09 and
  15:41), and the chart refused the whole history over one of them. Bars
  before the open are left out and the day's first bar opens at their last
  price, a bar running past the open moves to it, and a bar at or after the
  close joins the session's last bar. Today's daily candle is left out until
  TradeSmart's quote carries all its prices, instead of drawing a drop to
  zero (marketcalls/openalgo#2570, OpenAlgo web acc859d1e).

### Master contract

- A master contract downloaded before the 08:00 IST cutoff is downloaded
  again at 08:00 while that broker's session is live, or as soon as the
  computer wakes after it, so a session signed in early in the morning no
  longer trades the whole day on the list from before the cutoff (OpenAlgo
  web b6217a0d8, marketcalls/openalgo#2533). A download already running is
  waited out for about 15 minutes.
- Signing in again to the same broker on the same day keeps the symbols
  already loaded instead of reading the whole stored master contract
  again.

### Order Book

- A stop-loss (SL or SL-M) order waiting for its trigger can be modified
  and cancelled from the Order Book, counts in Cancel All (and, in analyzer
  mode, in the Open card), has its own Trigger Pending filter, and a
  status the page has no style for shows in its own words rather than as
  open (OpenAlgo web 1573abdb0). The sandbox's Cancel All always
  cancelled such orders on the desktop; OpenAlgo web's now does too.

### Sandbox

- The order book and order status report a stop-loss order waiting for its
  trigger as `open`, as Zerodha's order book does, where they said
  `trigger pending`; the order-update stream still says `trigger pending`
  (OpenAlgo web 37a0b0cdc). The order book statistics count it in
  `total_open_orders` and no longer carry `total_trigger_pending_orders`.
  A strategy tested in analyzer mode now sees the status it sees live on
  Zerodha; treat both `open` and `trigger pending` as working.

### Fixed

- A failed reply from OpenAlgo no longer reads as a success on any page,
  and a broker that signs in on its own card logs in only when OpenAlgo
  says it did. The order, modify, basket, stop-loss, save-strategy and
  add-model dialogs no longer show the previous values for a moment when
  they open, order, trade and position rows keep their own state when the
  list changes, and the WebSocket test pages no longer reconnect after you
  leave them (OpenAlgo web d65432608).

### Security

- react-router is updated to 8.5.3 and ws to 8.23.1 for three high-severity
  advisories (GHSA-2rq8-3rm6-2w8f, GHSA-qhgm-jj2j-75wj, GHSA-37g9-w4hg-h9qr;
  OpenAlgo web 4ea7139a3). The app never ran the affected code: the first
  two are in server-side rendering, which the app's pages do not use, and ws
  runs only under Node.js in the test tools, never in the app's window.
- curve25519-dalek is updated to 5.1.0 and ed25519-dalek to 3.0.0 for
  RUSTSEC-2026-0620, a wrong result in the AVX-512 arithmetic of
  curve25519-dalek, which the Groww live feed's sign-in and WhatsApp alerts
  use. The app was never built with that code switched on. pin-project-lite
  moves to 0.2.19, since every earlier 0.2 release was withdrawn.
- Every request body OpenAlgo reads as JSON is read through one path, after
  the size limit is checked, and the Groww live feed no longer signs in with
  an empty nonce. This closes the 15 findings code scanning raised; nothing
  changes in what the app accepts or answers.

### Not checked with a live account

These follow OpenAlgo web and pass tests with recorded broker replies, but
were not checked with a live account before the release:

- IndMoney MCX orders, GTT orders and the live feed (marketcalls/openalgo#2529).
- Kotak finding an order whose reply was lost by the tag it was sent with
  (marketcalls/openalgo#2552).
- Kotak's and Zerodha's available cash, Zerodha's kept fills and GTT book, and
  TradeSmart's charts (marketcalls/openalgo#2557, #2548, #2506, #2511, #2568,
  #2570).
- Device sign-in and chart sync with the released mobile and TV apps; they are
  covered by automated tests that follow the apps' documented requests.

### Known limitations

- The live feed does not go through the built-in ngrok tunnel, so a device
  there gets REST only; live prices on a device need your local network.
- Logging out of OpenAlgo locks it, as before, so signed-in devices wait
  ("OpenAlgo is locked") until you sign in on the computer again; nobody is
  signed out. On OpenAlgo web devices keep working after a logout.
- Through the tunnel every device shares one limit on waiting sign-in
  requests, so a stranger who knows the tunnel address can keep new sign-ins
  through it from starting. Devices on your network and devices already
  signed in are not affected (docs/security/known-residuals.md).
- OpenAlgo web's newer Agent work (marketcalls/openalgo#2567 and the changes
  after it) comes in 1.0.12.

## 1.0.10

OpenAlgo web's work of 17 to 26 November. Sandbox trades now pay brokerage
and the statutory charges a live account pays, from the first fill after you
update; one switch on the new Charges page turns them off, and a Brokerage
Calculator and `/api/v1/charges` price an order before you place it.
**Pocketful users, read Brokers before you update:** Pocketful moved to its
new API, you must register a custom redirect URL on Pocketful's portal before
you log in, and some saved Pocketful symbols change. **TradeSmart users:**
BSE futures and options take their underlying's name (SENSEX, BANKEX) after
the next master contract download; close a sandbox position in one before
you update. **OpenScript users:** intraday
`req.timeframe` reads such as 10, 20, 30 and 60 minutes now count from the
session open (09:15 to 10:15 for an hour on NSE), so a strategy that uses
them can signal on different bars; backtest it again before you run it Live.
**5paisa XTS users:** if live prices do not start after the update, log out
of 5paisa XTS and log in once. Zerodha holdings now count pledged and T1
shares, so a pledged stock no longer shows 0 shares. Also: live order updates
from Tradejini, Groww and Sahi's own streams, Flattrade order updates that
survive a dropped connection, iBulls and Shoonya, Flattrade and Firstock stop
orders priced off their trigger, 5paisa XTS live prices that stay connected,
an Agent that reads web pages, openalgo-charts 2.7.5 with Pivot Points,
OpenScript reads at any minute timeframe, and weekly and monthly charts for
every broker. If you run 1.0.9, OpenAlgo offers this update in the app;
choose Update when no live strategy or active workflow is running. The update
adds the charge columns to your sandbox data by itself, after its usual
backup.

### Sandbox

- **Sandbox trades pay brokerage and statutory charges**
  (marketcalls/openalgo#2496, OpenAlgo web 4bce67c35). Every fill pays
  brokerage under your plan for its segment, plus STT or CTT, exchange
  charges, SEBI fees, stamp duty and GST at the published rates, taken from
  your sandbox balance. Buying 50 RELIANCE for delivery at 2,500, for
  example, pays 172.28.
- Charges start with the first fill after you update; earlier trades paid
  nothing and stay that way. One switch on the Charges page turns every
  charge off. A crypto venue (Delta Exchange) pays only the venue fee you
  enter, and nothing until you enter one (marketcalls/openalgo#2496).
- **Charges page** (the Charges button on the Sandbox page): set your
  brokerage per segment as an amount per order, a percentage of the trade
  value, or the lower of the two. The default is 20 per order or 2.5%
  (delivery), 0.1% (intraday) or 0.03% (futures), whichever is lower, and 20
  per order for options. Its Transaction Costs tab shows what your sandbox
  trades cost over a date range, by segment, IST day and trade, with a CSV
  export (marketcalls/openalgo#2496, OpenAlgo web c38c5810f).
- **Brokerage Calculator** (the Calculator button): one card per segment
  works out a buy and a sell as you type, with brokerage, every statutory
  charge, points to breakeven and net P&L. Logged in to a crypto venue it is
  a Fee Calculator. A profit reads in a darker green in the light theme than
  on OpenAlgo web, so it can be read against the white card
  (marketcalls/openalgo#2496).
- In analyzer mode, My P&L shows today's and total charges with the net
  figures and a charges column per day and per trade. P&L itself is still
  shown before charges, as a broker's position book shows it. The daily and
  trade CSV exports gain Charges and Net MTM columns, and Reset to Defaults
  also restores the default brokerage plan (marketcalls/openalgo#2496).
- While your broker's feed is slow to answer, sandbox orders no longer pile
  up subscribe and unsubscribe requests: one no longer needed is dropped
  before it is sent, so the next new symbol streams at once. A symbol the
  sandbox had to turn away while too many waited is asked for again, and its
  orders are checked by polling meanwhile (OpenAlgo web 398f614cc, after
  marketcalls/openalgo#2192).

### Brokers

- **Pocketful moved to Pocketful's new API. Pocketful users, before you log
  in after updating:** on the Pocketful API portal, edit your app, choose
  Enter Custom URL and register the redirect URL shown on Broker
  Configuration (`http://127.0.0.1:5000/pocketful/callback` by default);
  Pocketful's default redirect does not bring the login back to OpenAlgo
  (marketcalls/openalgo#2467, OpenAlgo web a1d539764). Broker Configuration
  now calls your keys App ID and App Secret; the values you saved stay.
- A Pocketful session from 1.0.9 is checked against the new API when
  OpenAlgo starts: if Pocketful still accepts it you carry on, otherwise
  OpenAlgo sends you to Select Broker to log in again. A login you declined,
  or one Pocketful refused, is now explained on the broker's card
  (marketcalls/openalgo#2467).
- **Pocketful: some saved symbols change** after the next master contract
  download, which now comes from Pocketful's new host. BSE stocks keep their
  whole name (BAJAJ-AUTO, not BAJAJ), BSE indices take OpenAlgo's names
  (AUTO is BSEAUTO), NSE indices other than NIFTY, BANKNIFTY, FINNIFTY,
  MIDCPNIFTY, NIFTYNXT50 and INDIAVIX are written in capitals without spaces
  (NIFTYIT), and MCX contracts on underlyings with digits carry their whole
  name (SILVER10030NOV26FUT). Close any sandbox position you hold under an
  old name before you update: after the download the sandbox no longer finds
  that name, so it cannot close the position. Then change strategies,
  watchlists (Historify's too) and alerts to the new names yourself; OpenAlgo
  moves none of them (marketcalls/openalgo#2467).
- Pocketful: NSE stocks traded in the BE, BZ, RR, IV, SM and ST series are
  listed under their base symbol (HFCL, EMBASSY), so a Nifty 500 list finds
  all 500 stocks. A master contract download that fails keeps the symbols
  you had and says so (marketcalls/openalgo#2467).
- Pocketful takes only priced orders from its API, so a MARKET order goes out
  as a LIMIT a little past the last price and an SL-M as an SL a little past
  its trigger. A MARKET order is refused when no live price is available,
  and an SL-M when the instrument has no tick size; use a LIMIT or SL order
  then (marketcalls/openalgo#2467).
- Pocketful positions are read net, so smart orders and Close All see
  carry-forward positions, and Close All names every position it could not
  close. The order book reads both of Pocketful's order lists and says so
  when either cannot be read, instead of showing no open orders
  (marketcalls/openalgo#2467).
- Pocketful funds show available cash, collateral from pledged holdings and
  margin in use again, instead of 0. The margin calculator works, pricing a
  basket in one request so spreads and hedges net as they do in Pocketful's
  app; MCX and currency legs are refused with a sentence saying so
  (marketcalls/openalgo#2467).
- **Pocketful GTT orders work live**, single trigger only: an OCO is refused
  before anything is sent, so place the stop-loss and the target as two
  GTTs. Pocketful does not cancel one when the other fires: cancel the other
  yourself, or it can later open a new position. Every Pocketful GTT needs an
  expiry: send `expires_at` to choose one, otherwise an F&O GTT lapses with
  its contract and any other after 365 days. A MARKET GTT goes out as a
  LIMIT priced from its trigger with market price protection
  (marketcalls/openalgo#2467).
- A Pocketful GTT whose answer was lost or unclear is never sent twice:
  OpenAlgo says it may or may not have been created and asks you to check
  the GTT order book first (marketcalls/openalgo#2467).
- Pocketful quotes, depth and multiquotes come straight from Pocketful's
  REST API, as on OpenAlgo web; a quote's depth shows the best bid and ask,
  and the full five-level book is on the live feed. Pocketful now has
  history for charts, Historify and `/api/v1/history` at 1m to 1h and daily,
  with open interest on NFO futures and options (marketcalls/openalgo#2467).
- **Zerodha: pledged and T1 shares count in your holdings**
  (marketcalls/openalgo#2503, OpenAlgo web 8128336df). A stock pledged as
  margin collateral showed 0 shares and a value of 0, and shares bought the
  day before were left out until they settled. The Holdings page,
  `/api/v1/holdings` and the portfolio totals now count settled, T1 and
  pledged shares together, as Kite does.
- With that, a Live OpenScript strategy on Zerodha that holds such delivery
  shares sells them when you Stop it, where before it read them as already
  closed. It still never sells more than its own orders bought or your
  account holds (marketcalls/openalgo#2503).
- **TradeSmart: BSE futures and options carry their underlying's name, so
  saved symbols change** (marketcalls/openalgo#2475, OpenAlgo web
  9a12bd0f7). They were named after TradeSmart's internal codes
  (BSXOPT03DEC2689500PE, SX50FUT26NOV26FUT), so the SENSEX and BANKEX option
  chains found nothing. From the next master contract download they are
  SENSEX03DEC2689500PE, SENSEX5026NOV26FUT and BANKEX26NOV2626000CE, as on
  OpenAlgo web; enter the new name wherever you saved the old one, and
  close a sandbox position held under an old name before you update.
- TradeSmart: stock tick sizes are the ones TradeSmart sends (RELIANCE 0.1,
  not 0.001), every NSE stock and index is typed EQ, 1-minute history opens
  each session at 09:15 without the pre-open bar, and daily history of
  NIFTY, BANKNIFTY, FINNIFTY and INDIAVIX comes back in full instead of only
  today's candle (marketcalls/openalgo#2475).
- **iBulls: MARKET and SL-M orders go out priced with market price
  protection** (marketcalls/openalgo#2466, OpenAlgo web 6a8e3febd). A MARKET
  order is sent as a LIMIT just past the last traded price and an SL-M as a
  stop-limit priced off its own trigger, when you place, modify and close
  all positions. Without a tick size or a last price a MARKET order still
  goes out as MARKET; an SL-M that cannot be priced is refused before it is
  sent, with the reason.
- Symphony XTS brokers (5paisa XTS, Jainam XTS, CompositEdge, RMoney, IIFL,
  iBulls, Wisdom Capital): every order keeps its own order id. XTS ids run to
  20 digits, and the order and trade books showed a whole day's orders under
  one id. A position carried overnight shows the average price you traded
  at, not XTS's previous close (marketcalls/openalgo#2468, OpenAlgo web
  5b06d255d).
- **Shoonya, Flattrade and Firstock: an SL-M order's limit comes from its
  trigger price, not the last traded price** (marketcalls/openalgo#2495,
  OpenAlgo web 3f7fcd295). A SELL stop at 980 with the stock at 1000 went
  out with a limit near 995 and, once triggered, waited above the market;
  it now goes out at 975.10, the protection buffer past the trigger. An
  SL-M without a trigger price is refused before it is sent. Firstock prices
  a modified SL-M the same way; on Shoonya and Flattrade a modified SL-M
  still goes out as a plain SL-M, as on OpenAlgo web
  (marketcalls/openalgo#2393).
- **Flattrade: an order filled in parts is counted once in the trade book**
  (marketcalls/openalgo#2480, OpenAlgo web 1e1d2ad1e, issue #2464). A SELL
  120 filled 60 + 60 showed 240 sold, and Scalping showed more sold than
  bought on a flat position; each row now shows its own fill. The order
  status of such an order reports the average of its fills (316.02 for 60
  at 316.05 and 60 at 315.99), where OpenAlgo web reports one fill's price.
- **Flattrade: intraday history opens each session at the exchange's
  opening price** (marketcalls/openalgo#2482, OpenAlgo web 9f8ad8246).
  Pre-open bars are left out and the first bar opens at the price the
  pre-open discovered, with the session start from OpenAlgo's market
  calendar, Muhurat included. Candles already stored in Historify stay as
  they were: delete the affected Flattrade symbols there and download them
  again.
- Flattrade: contracts that tick in steps other than 0.05, such as
  NATGASMINI on MCX at 0.10, get their exchange tick size from the next
  master contract download, so the chart and the order ticket no longer
  offer prices Flattrade rejects (marketcalls/openalgo#2508, OpenAlgo web
  702153110). The download reads these tick sizes from Shoonya's public
  symbol files, as OpenAlgo web does; if they cannot be read, contracts keep
  the fixed tick they had before.
- 5paisa XTS: the trade book shows each fill with its own quantity, price
  and time. Replaced and pending orders show as open, and Cancel All cancels
  them, except one already being cancelled. Cancel All also still cancels
  stop orders the order book shows as Trigger Pending, which OpenAlgo web
  now leaves working. Funds come from the consolidated balance, futures
  in the master contract are never taken for options, and the 1-second
  interval is gone (marketcalls/openalgo#2504, OpenAlgo web 5749d4126).
- 5paisa XTS: history is fetched up to a year per request, so a long
  1-minute download takes far fewer requests and no day is skipped
  (marketcalls/openalgo#2490, OpenAlgo web 19f993c92).
- Nuvama: an account with no orders today shows an empty order book instead
  of an error, and Cancel All finds nothing to cancel instead of failing
  (marketcalls/openalgo#2479, OpenAlgo web 498c356e5).

### Live prices and order updates

- **Tradejini: live order updates** (marketcalls/openalgo#2477, OpenAlgo web
  33158269c). Your Tradejini orders reach the order-update stream as they
  change, with Tradejini's reason for a rejection, so `subscribe_orders` in
  the Python SDK and Flow's order-update trigger hear them. Each update names
  the OpenAlgo symbol the order book gives that order, where OpenAlgo web
  names Tradejini's own trading symbol. If Tradejini refuses your login,
  order updates stop until you log in to Tradejini again.
- **Groww: order updates arrive as they happen**, from Groww's own order
  stream for equity and F&O orders, instead of a read of the order book every
  five seconds (marketcalls/openalgo#2474, OpenAlgo web f0a50b038). If Groww
  does not answer the read that completes an update, the update still
  arrives with its status and quantities, and its prices show 0.
- **Sahi: order updates** arrive from Sahi's order stream, with the same
  symbols, prices and statuses as the order book, on a connection of their
  own beside your live prices (marketcalls/openalgo#2474). When your Sahi
  login expires, order updates stop until you log in to Sahi again.
- **Flattrade: order updates are no longer lost when the live connection
  drops** (marketcalls/openalgo#2507, OpenAlgo web 73599f37c). After a
  reconnect OpenAlgo reads the order book once and sends the fills,
  rejections and cancellations it missed, without repeating any. After 03:00
  IST, Flattrade's prices and order updates wait for your next Flattrade
  login instead of reconnecting with the old one.
- **5paisa XTS: live prices stay connected** (marketcalls/openalgo#2484,
  #2504, OpenAlgo web 5749d4126). The feed uses the same market data session
  as quotes and history, so they no longer log each other out at every
  reconnect. After a reconnect every subscribed symbol keeps streaming, and
  one symbol 5paisa refuses no longer stops the others in the same request.
- Pocketful: live prices and depth follow Pocketful's new API with OpenAlgo
  web's fields, market depth never shows the average price as the last
  price, and order updates arrive on their own connection
  (marketcalls/openalgo#2467).
- AliceBlue: live quotes and depth carry open interest under `oi` as well as
  `total_oi`, the change as `percent_change` as well as `change_percent`,
  today's upper and lower circuit, and the last trade time as
  `last_trade_time` (marketcalls/openalgo#2473, OpenAlgo web de8456ab3).
- Wisdom Capital: when Wisdom refuses a batch of instruments, for example a
  contract it no longer streams after a reconnect, the others are subscribed
  one at a time instead of all losing their live prices
  (marketcalls/openalgo#2469, OpenAlgo web 11b53225e).
- OpenAlgo web now closes WebSocket clients when your broker login changes,
  so they connect again (marketcalls/openalgo#2277). It also reads Zerodha's
  open interest correctly in live quotes (marketcalls/openalgo#2494), and
  Dhan's live prices no longer freeze on a short message after a quote
  (marketcalls/openalgo#2509, OpenAlgo web f83592a0b). OpenAlgo Desktop
  already did all three; nothing changes here.

### API

- **New: `POST /api/v1/charges`** gives the charges of an order before you
  place it, laid out as on OpenAlgo web, with only your API key, in live and
  analyzer mode alike (marketcalls/openalgo#2496, #2497). It is in the API
  Playground, which now also lists the Slack and Discord notify requests. A
  trade value too large to price is refused with a message; OpenAlgo web
  prices any size.
- In analyzer mode `/api/v1/funds` carries `today_charges` and
  `total_charges` (marketcalls/openalgo#2496).
- `placegttorder`'s `expires_at` reaches live Pocketful GTTs, as on OpenAlgo
  web; other live brokers ignore it, as before. `gttorderbook` with
  `"status": "all"` returns Pocketful's GTT history
  (marketcalls/openalgo#2467).
- The Python SDK reference, the strategy orders page and the Flow import
  format now trade NIFTY in lots of 65 (marketcalls/openalgo#2496).

### Agent

- **The Agent can read web pages, not only search** (OpenAlgo web
  46af9591f, a2ae9f1fa). Store a Firecrawl or TinyFish key under Web search
  on the Agent settings page, and "get the fundamentals for Reliance from
  Screener" becomes a search and a read of the page it found. Test on either
  key runs a search and a page read.
- Company figures come from your preferred sources first: screener.in,
  scanx.trade and tickertape.in by default, up to five in your order on the
  Agent settings page. The Agent searches the open web only when none of
  them has the page, and says so (OpenAlgo web 46af9591f).
- A failed web search goes on to your other providers that have a key
  (Tavily, Firecrawl, TinyFish) before DuckDuckGo. If DuckDuckGo is your
  chosen provider it is still asked first; OpenAlgo web sends every search to
  a keyed provider first once you store a key (OpenAlgo web 5e19ce407).
- A follow-up such as "get the market cap of it" keeps the company you named
  earlier in the conversation, and each earlier message is redacted whole
  before it is used, so a key you once pasted cannot leak through a cut
  (OpenAlgo web 5e19ce407, 1ed72181e).
- A reply may make 10 web calls by default, up from 5. Every request that
  goes out counts, failed ones included, while the daily cap counts only
  answers, so a provider outage does not use up your day (OpenAlgo web
  46af9591f, a2ae9f1fa).
- Claude models, from Anthropic or through OpenRouter, reuse the Agent's
  tool list and instructions from one call to the next within a reply, so a
  reply that searches and reads costs less and starts sooner. The date, time
  and chart symbol now come last in the instructions, so a new minute does
  not throw the saved part away (OpenAlgo web d941bb3b1).
- The Agent computes 128 indicators; the new one is the Relative Volatility
  Index (`rvi_volatility`), and the Relative Vigor Index stays `rvi`
  (OpenAlgo web c8b2896ca, 348b7edf7). The numbers are openalgo 2.0.5's
  plus 2.4.1's `rvi_volatility`; OpenAlgo web runs 2.4.1, whose psar, vwap,
  pivot points and some warm-up periods can differ.
- Agent requests on a ChatGPT plan now identify themselves to OpenAI as
  OpenAlgo web's do (OpenAlgo web 5a5a60bfc).
- The Agent's OpenScript skill gains a worked multi-timeframe example, a
  5-minute study reading the 15-minute and hourly EMA, and notes on the
  mistakes such reads invite (OpenAlgo web 7a92a704c).

### Charts and OpenScript

- `/trading`, Historify and every chart now use openalgo-charts 2.7.5 (from
  2.7.3; OpenAlgo web 501198289, 908764bb9). Pivot Points Standard is in the
  study picker (Traditional, Fibonacci, Woodie, Classic, DeMark or Camarilla
  levels from the previous day, week, month, quarter or year), the clock menu
  and Chart settings list 30 timezones, and the settings windows of the
  Historify and strategy charts drag by their title bar.
- If you wrote your own indicator with the id `pivot-points`, it now
  replaces the built-in study; rename your file's id to keep both
  (OpenAlgo web 501198289).
- **Weekly and monthly charts on `/trading` load for brokers with no weekly
  or monthly history**, built from daily bars in a few large requests. A
  ten-year monthly chart no longer stops with "Unknown or incompatible
  source alignment" for the years before 2020 (marketcalls/openalgo#2443,
  #2384, OpenAlgo web 6c9d35b61).
- **The `/trading` watchlist opens on Symbol, Last, Chg and Chg%**
  (marketcalls/openalgo#2276, OpenAlgo web 39933fc6b). Chg is added once to
  a watchlist that showed Last and Chg% only, and turning it off again in
  Customise columns is remembered. The watchlist opens a little wider (392
  pixels) to hold it, and a width you dragged it to is kept.
- Watchlist prices and moves show to the paisa at every size (25,349.65, not
  25,349.7), currency contracts to four decimals, and an instrument on its
  previous close reads 0.00 with no sign or colour. The column labels stay at
  the top while the rows scroll, and a row reached with Up is no longer
  hidden under them (marketcalls/openalgo#2276).
- **OpenScript reads any minute timeframe** in `/trading` studies and
  backtests: fifteen, twenty-five or three minutes on a ten-minute chart,
  where only whole multiples ran before. A backtest fetches the finer bars a
  strategy needs and can read another instrument with `req.symbol`
  (openalgo-script 0.9.0, OpenAlgo web 264b3c2a7, b7f750c62); OpenAlgo
  Desktop also fixes a fault in the web's backtest that fetched none of
  these bars.
- **Changed: intraday OpenScript reads start at the session open.** A
  60-minute `req.timeframe` read on NSE ran 09:15 to 09:30 and then 09:30 to
  10:30; it now runs 09:15 to 10:15, like the broker's hourly candles, and
  10, 20 and 30 minute reads change the same way. Studies and backtests that
  use such reads show different numbers after the update, matching the
  chart, and a live run counts from the same open (OpenAlgo web 264b3c2a7).
- A strategy run live from the Strategies panel still reads only whole
  multiples of its interval: a fifteen-minute read on a ten-minute
  deployment is refused as the run starts, and the run log names the read,
  as on OpenAlgo web (OpenAlgo web 264b3c2a7).
- A backtest also fetches a finer read whose interval divides the chart's,
  such as `"15m"` on an hourly chart (OpenAlgo web e44126d67). On a chart
  such a read still draws nothing on openalgo-script 0.9.0: write the
  minutes as a bare number (`"15"`) until the next release of the language.

### Fixes

- Live strategies and scalping stops take their live prices again after a
  new broker login (a re-login, the daily boundary). Before, a Live run fell
  back to polling prices every 2 seconds and a scalping stop got no streamed
  price, and when either ended it could stop the live prices of another
  holder of the same instrument (the desktop's counterpart of OpenAlgo web
  9512aa5fe, marketcalls/openalgo#2277).
- The sandbox follows the same rule: after a new broker login it takes its
  symbols' prices again, and a sandbox fill or cancel no longer stops the
  live prices a strategy, scalping stop, Flow workflow or WebSocket client
  took on the same symbol.
- Scalping: settling an order the broker's book confirms no longer holds up
  the app's handling of prices and stops while the database writes; on a slow
  disk that pause reached a third of a second.
- OI Profile: when a broker's history carries no open interest (Pocketful's
  chart candles), the previous day's OI shows as unknown, not 0, so the
  change no longer shows the whole OI as one day's build-up
  (marketcalls/openalgo#2467).
- Action Center: an approved live GTT whose broker answer was lost or
  unclear stays unconfirmed instead of rejected, so it cannot be approved and
  sent a second time (marketcalls/openalgo#2467).

### Security

- The Agent opens only a page whose address you wrote, one its own search
  returned in the same reply, or a Screener page for a symbol you named,
  never a private or local address (OpenAlgo web 46af9591f, a2ae9f1fa).
  OpenAlgo Desktop checks a typed address more strictly than OpenAlgo web:
  evil.com is not taken from notevil.com in your message, an address with
  hidden characters is refused, and earlier messages add at most four words
  to one search.
- Firecrawl and TinyFish keys are stored encrypted like your other keys,
  shown only as a fingerprint and never written to a log. The Pocketful
  sign-in, and the new Tradejini, Groww, Sahi and Pocketful order
  connections, keep their codes and tokens out of the logs; the release's
  security review checked each.

### Known limitations

- Sandbox charges leave out depository (DP) charges on a delivery sell and
  STT on an option exercised at expiry. A same-day delivery buy and sell
  pays delivery rates on both sides, NCDEX uses the MCX rates, and STT and
  stamp duty are rounded on each fill, so a day of many small fills can
  differ from a contract note by a rupee or two.
- 5paisa XTS: if you were logged in when you updated, your session resumes
  but its live prices may stay off until you log in to 5paisa XTS again;
  quotes and history recover by themselves. Log out of 5paisa XTS and log in
  once if live prices do not start.
- Pocketful was rebuilt from OpenAlgo web's plugin without a Pocketful
  account. Pocketful tokens expire at midnight while OpenAlgo keeps the
  session until about 03:00 IST, so in between Pocketful asks you to log in
  again. Pocketful history refuses a range longer than about ten years in
  one request. Each week of one-minute history counts as one of the 10,000
  market data requests Pocketful allows a day.
- On a special-session day (Muhurat), a live OpenScript run counts its
  intraday reads from the regular 09:15 open, as the chart and backtests do,
  where OpenAlgo web's runner uses that day's own session.
- Sound alerts and native notifications (issue #222) are not in this
  release.
- Some broker behaviour can only be confirmed with a real login during
  market hours; OpenAlgo follows OpenAlgo web there, and the checks are
  listed in docs/web-sync/sync-2026-11-26.md and
  docs/port/feed-live-checks.md.

## 1.0.9

OpenAlgo web's work of 13 to 17 November. Nuvama is the 39th broker, with
its live prices, market depth and order updates. **Zerodha users, read
Brokers before you update:** NSE stocks that Kite names with a series
suffix (HFCL-BE, EMBASSY-RR) go by their base symbol (HFCL, EMBASSY) after
the next master contract download, so a symbol you saved with the suffix
has to change. AI clients find index quotes and SENSEX expiries without
being told the exchange, scheduled Flow workflows and Historify downloads
keep to their times while the database is busy, and the Latency Monitor
shows order speed apart from history and quote calls. Also: Historify's
Bulk Add says which symbols it could not add, Scalping's realized P&L stays
put when you add to a position you partly exited, and openalgo-charts 2.7.3
with a price axis that steps by whole ticks. If you run 1.0.8, OpenAlgo
offers this update in the app; choose Update when no live strategy or
active workflow is running.

### Brokers

- **Zerodha: NSE series stocks now use their base symbol. This is a
  breaking change for Zerodha users** (marketcalls/openalgo#2463, OpenAlgo
  web 6716dd6f2). Kite names an NSE stock traded outside the EQ series with
  its series: HFCL-BE, STLTECH-BE, EMBASSY-RR, BIRET-RR, BAGMANE-RR (the
  -BE, -BZ, -RR, -IV, -SM and -ST series). From the next master contract
  download after you update, OpenAlgo finds these under the symbol NSE
  lists them by, HFCL, STLTECH, EMBASSY, BIRET, BAGMANE, as OpenAlgo web
  does, so a Nifty 500 list pasted as `SYMBOL,NSE` finds all 500 stocks
  instead of 495. Orders, quotes and history still reach Zerodha under
  Kite's own name. A stock keeps its suffix only where the base name
  already belongs to another NSE stock, so two stocks never share a symbol.
- After that download HFCL-BE names nothing: an order, quote or history
  request for it is refused as an unknown symbol. Your Zerodha holdings,
  positions, orders and trades show HFCL. Your own programs and alerts
  (Python SDK, TradingView, Amibroker, Excel) must send HFCL.
- OpenAlgo moves these to the base symbol for you, right after the
  download: in sandbox mode your holdings, positions, open orders, trades
  and GTT orders, and in the Strategy module the positions and orders each
  strategy's book holds, so you can still sell, net and close them. If you
  hold the same stock under both names there, the old row is left as it is
  and the app log says so. OpenAlgo web moves none of these.
- Change these yourself to the base symbol, because OpenAlgo leaves them
  under the old one:
  - Scalping: a stop on HFCL-BE and HFCL-BE in the scalping list; set the
    stop again on HFCL.
  - Strategy module strategies and OpenScript deployments that name
    HFCL-BE: edit the symbol, and close a position a run holds under the
    old name from the Positions page.
  - Action Center orders queued for HFCL-BE: reject them and place them
    again.
  - Chartink symbol mappings: map the base symbol.
  - `/trading` watchlists, chart alerts and Flow workflow nodes: replace
    the symbol.
  - Historify: a watchlist row for HFCL-BE fails every download until you
    replace it, and the candles already stored stay under HFCL-BE; add
    HFCL and download again.

- **Nuvama** (API Connect) is the 39th broker (marketcalls/openalgo#2461).
  On Broker Configuration save the API key and API secret of your API
  Connect app and your Nuvama account ID, and register the redirect address
  the page shows (`http://127.0.0.1:5000/nuvama/callback` by default) with
  that app.
  Login with Nuvama takes you to Nuvama's login page; Nuvama does not send
  back OpenAlgo's sign-in reference, so OpenAlgo checks that the login is
  the account ID you saved, and refuses any other.
- Nuvama orders, modify and cancel, the order, trade and position books,
  holdings, funds, quotes, five-level depth and history follow OpenAlgo
  web's Nuvama plugin. A MARKET order is sent as a LIMIT order priced off the last
  price with market price protection, and an SL-M order as a stop-limit
  order off its trigger price, which is how Nuvama takes them.
- Nuvama's live prices and depth stream to `/trading`, the watchlists, the
  sandbox and your WebSocket clients with the same frames OpenAlgo web
  sends, and a field Nuvama did not send is left out, never shown as 0.
  Order updates arrive from Nuvama's order stream as they happen.
- Nuvama's hourly and 30-minute bars start at 09:15, on the exchange's
  session, as on OpenAlgo web; Nuvama itself sends them from 09:00.
- Nuvama has no margin calculator in its API. Asking for a margin with
  Nuvama, Rupeezy or HDFC Securities logged in now answers OpenAlgo web's
  "Margin calculation not supported for broker" (HTTP 404), the same
  answer your programs get from the web.

### MCP

- `get_quote` and `get_expiry_dates` find an index from its symbol alone:
  NIFTY and SENSEX are quoted on NSE_INDEX and BSE_INDEX, and SENSEX,
  BANKEX and SENSEX50 expiries are looked up on BFO. Before, an AI client
  that named only the symbol got a failed quote or no SENSEX expiries. An
  exchange the client names is used as given (OpenAlgo web f456b3216).

### Flow and Historify

- A scheduled workflow runs at its time while the database is busy,
  instead of each due workflow waiting up to five seconds in turn. Its next
  run time is saved as soon as the database takes it, so a restart soon
  after does not run the workflow a second time (OpenAlgo web ceb116807,
  issues #2355 and #2326).
- Historify's scheduled downloads follow the same rule: a download starts
  on time during an import, and a restart within five minutes of a
  scheduled download does not download again (OpenAlgo web ceb116807).
- Historify's Bulk Add tells you which symbols it could not add and why,
  and keeps only those in the box to correct and add again; the others are
  added. Before, it said how many were added and dropped the rest without a
  word (marketcalls/openalgo#2463).
- A symbol written with an underscore for a hyphen or an ampersand, as
  TradingView writes them (BAJAJ_AUTO, M_M), is added to the Historify
  watchlist under its master contract name (BAJAJ-AUTO, M&M) when exactly
  one symbol fits, and Bulk Add names each one it renamed. When two symbols
  could fit, it is refused with both named, so you pick. A symbol in the
  master contract as you wrote it is always taken as written.

### Monitoring

- The Latency Monitor reports each group of calls on its own: Orders,
  Account and books, Market data, Options, Symbols and settings, and Tools
  and alerts. It opens on Orders, so history and quote calls no longer
  pull down the order speed you read there. The broker table, the recent
  calls and Export to CSV follow the group you pick; All calls is there for
  the total (OpenAlgo web c46a4b19a).

### Scalping

- Realized P&L no longer moves when you add to a position you have partly
  exited. A buy after a partial exit used to re-price the exit already
  booked, so the MTM drifted from the broker's and the sandbox's while you
  held the rest. When today's trades account for the whole open quantity,
  realized P&L is now exact; a lot carried from an earlier day keeps the
  earlier estimate (marketcalls/openalgo#2437, issue #2434).
- A position you opened today and have not reduced shows a realized P&L of
  exactly 0.00, instead of a red -0.00 that came and went with the price.

### Charts

- `/trading`, Historify and every chart now use openalgo-charts 2.7.3 (from
  2.7.2), a correctness release (OpenAlgo web c16c52799):
  - the price axis steps by whole ticks when the instrument's tick size is
    known, and a log scale fits a low at or below zero;
  - a chart alert fires on a crossing inside the bars a history refresh
    adds;
  - order lines stay on the chart when one order book read fails, and a
    cancel from the chart checks the broker's answer as modify does;
  - an indicator on a timeframe the chart's bars do not divide into (5
    minutes on a 3-minute chart) is refused with a message instead of
    drawn from buckets of the wrong length;
  - CPR, KAMA, HalfTrend, Renko, point and figure, Kagi and the TPO and
    volume profiles are corrected, and fills are painted only for the bars in
    view.
- If a saved indicator cannot be restored when a chart opens, the chart
  says "Indicators could not be restored" and keeps your saved list, instead
  of saving the empty chart over it.

### Known limitations

- Nuvama was built from OpenAlgo web's Nuvama plugin without a Nuvama
  account. Its sign-in, orders and feed follow the web's, and the checks
  that need a real login during market hours are listed in
  docs/release/broker-certification.md.
- Sound alerts and native notifications (issue #222) are not in this
  release.

## 1.0.8

OpenAlgo web's work of 11 and 12 November. Order alerts can now go to Slack
and Discord as well as Telegram and WhatsApp, from one Alerts page where you
choose which events each channel gets; Flow workflows and AI clients can post
there too. Sahi signs in with TOTP API keys. Also: Flattrade and Kotak Neo
margin figures, Paytm Money stop orders and cancels, market price protection
for stocks whose symbol ends in CE or PE, an order ticket that is ready as
soon as a broker login on the sign-in card completes, and openalgo-charts
2.7.2 with Elliott waves. If you run 1.0.7, OpenAlgo offers this update in
the app; choose Update when no live strategy or active workflow is running.

### Alerts

- One **Alerts** page in the profile menu replaces the Telegram Bot and
  WhatsApp Bot entries. It covers Telegram, WhatsApp, Slack and Discord:
  switch each on or off, send a test message, and choose which events it
  gets (orders placed, modified and cancelled, positions closed, basket,
  split and options orders, GTT orders). Telegram and WhatsApp keep sending
  every alert they sent before until you change them
  (marketcalls/openalgo#2435).
- Order alerts can go to a Slack or Discord channel through a webhook you
  save on the new Slack and Discord pages. The address is kept encrypted,
  never shown again and never written to a log. Only Slack's and Discord's
  own addresses are accepted, a post never goes to your computer or home
  network, and nothing in an alert can ping a whole channel
  (marketcalls/openalgo#2435).
- Your programs can post to Slack and Discord with your API key, at
  `/api/v1/slack/notify` and `/api/v1/discord/notify`, 30 a minute each, as
  on OpenAlgo web. Chart alerts on /trading can go there too
  (marketcalls/openalgo#2435).
- WhatsApp GTT alerts now name the symbol, triggers and trigger ID instead
  of a bare "Order Update"; other WhatsApp alerts read as before
  (marketcalls/openalgo#2435).

### Flow

- New Slack Alert and Discord Alert nodes (63 node types). The message is
  posted in the background, and one longer than the channel takes is
  shortened (marketcalls/openalgo#2440).

### MCP

- AI clients can post to your Slack and Discord channels with
  `send_slack_alert` and `send_discord_alert`; a Read only token can too, as
  with Telegram (marketcalls/openalgo#2440).

### Brokers

- Market price protection: a stock whose symbol ends in CE or PE (RELIANCE,
  BAJFINANCE, REDTAPE and others) now gets the equity buffer, not the
  options one. A MARKET buy of RELIANCE at 1339.7 is sent at 1346.4 instead
  of 1353.1. Contracts the master lists as options (OPTIDX, OPTSTK and the
  others) get the options buffer on GTT orders
  (marketcalls/openalgo#2446).
- Sahi: TOTP API keys can sign in. Login with Sahi opens a short card with
  one optional field: enter your authenticator code for a TOTP key, or leave
  it blank for a Regular key you approved in Sahi's API Dashboard today.
  Nothing about the code is saved. A wrong code, an unapproved key and too
  many attempts each say what to do (marketcalls/openalgo#2441, issue
  #220).
- Sahi: an order with a product the segment does not take (CNC on NFO, NRML
  on NSE) is refused before it is sent, naming the product to use
  (marketcalls/openalgo#2441).
- After you log in on a broker's sign-in card (Angel One, Kotak, 5paisa and
  the other card brokers, and Samco), OpenAlgo loads your API key, the
  broker's features and the trading mode before the dashboard opens, so the
  order ticket is ready at once (marketcalls/openalgo#2423).
- Flattrade: the margin calculator shows the basket's own margin, without
  the margin your open positions and orders already hold, as Flattrade's
  basket screen does with "Include existing margin" unticked
  (marketcalls/openalgo#2436).
- Kotak Neo: the margin calculator shows each order's own margin instead of
  adding your account's existing usage to every leg. A basket with a leg
  Kotak cannot price now fails with Kotak's reason instead of showing the
  margin of the other legs, or 0 (marketcalls/openalgo#2436, #2439).
- Flattrade, Kotak Neo: a basket with a leg that cannot be checked names the
  leg and asks you to check the symbol, exchange and expiry date
  (marketcalls/openalgo#2436, #2439).
- Paytm Money: SL-M orders are sent as stop orders with their trigger price.
  A stop order without a trigger price is refused before it is sent, on
  place and on modify (marketcalls/openalgo#2404).
- Paytm Money: an open (resting) order can be cancelled, and Cancel All
  cancels it too. A cancel that cannot go through says why
  (marketcalls/openalgo#2374).
- Tradejini: an order Tradejini accepted without an order id says to check
  the order book before placing it again, as OpenAlgo web does
  (marketcalls/openalgo#2444).
- Broker Configuration: the broker list and the API plan list can be read in
  dark mode (OpenAlgo web ca83d3062).

### Charts

- `/trading`, Historify and every chart now use openalgo-charts 2.7.2 (from
  2.6.9). The drawing tool icons on the rail are redrawn, each with an open
  ring at every point you place.
- The Patterns group has an Elliott waves section with five counts: impulse,
  correction, triangle, double combination and triple combination. Click the
  origin first, then the end of each wave. Waves are numbered from the
  second point, in parentheses. An impulse or correction drawn in 1.0.7
  loads with its origin on the end of its first wave; drag that point away
  to draw the first wave (OpenAlgo web afc3e133f, 169bf19d2, 12bb3069b).

### Security

- Telegram `/mode` tells the trading mode only to a chat linked with your
  current API key. After you generate a new key, send `/link` again
  (OpenAlgo web 81fe8eb41).
- OpenAlgo web's November security fixes were checked against the desktop.
  Live-update connections already needed a signed-in session, `/link`
  already checked the key on this computer, the desktop has no broker
  postback addresses, and a forgotten password is replaced by starting
  fresh in the desktop window, so there is no reset link to reuse. Tests now
  hold each of these.

### Known limitations

- Sound alerts and native notifications (issue #222) are not in this
  release.
- Some broker behaviour can only be confirmed during market hours with a
  real login; OpenAlgo follows OpenAlgo web there, and the remaining checks
  are listed in docs/port/feed-live-checks.md.

## 1.0.7

WebSocket parity with OpenAlgo web across all 38 brokers. Every price,
quantity, time, order book level and order update a broker sends now reaches
your apps on port 8765 as OpenAlgo web delivers it for that broker: the same
keys and names, the same numbers and units, and nothing the broker did not
send. Each broker is tested against OpenAlgo web's own adapter code on the
same broker messages; where OpenAlgo web is wrong (a wrong unit, a made-up 0,
lost or stale data), the desktop keeps the right value and the difference is
recorded. Subscribe and unsubscribe now tell the truth, live prices are spread
over several broker connections as on OpenAlgo web, and Dhan Sandbox streams
simulated prices. If you run 1.0.6, OpenAlgo offers this update in the app;
choose Update when no live strategy or active workflow is running.

### Live market data, every broker

- A price, quantity or time your broker did not send is left out of the frame
  instead of arriving as 0, in every mode; a real 0 still arrives as 0. No
  field ever arrives as null.
- A broker message without a traded price no longer reaches LTP or Quote
  subscribers with a price of 0; its order book still reaches Depth
  subscribers.
- When a broker sends only part of a quote, the rest from earlier in the same
  connection is kept. After a reconnect, nothing from before the outage is
  sent as current.
- The change since the previous close now comes with equities and futures as
  well as indices, under the names your broker's OpenAlgo web feed uses.
  Brokers whose OpenAlgo web feed sends no change on an index send none.
- Open interest reaches Quote subscribers whenever your broker sends it, and
  Depth no longer shows an open interest of 0 the broker never sent.
- Circuit limits, the 52-week range, best bid and ask, previous OI and OI
  change, the day's close and each broker's own extra fields arrive under the
  names your broker's OpenAlgo web feed uses, in the modes it sends them.
- `data.mode`, number types (445 or 445.0) and text times (Tradejini, the
  Noren brokers, Definedge) follow your broker's OpenAlgo web feed. `ltt` and
  `timestamp` are always epoch milliseconds.
- Market depth shows exactly the levels your broker sent: no added rows of
  zeros, and an emptied side is empty. With Depth 5 and Depth 20 (or 50) held
  on one symbol, each subscription gets only books of its own depth.
- With LTP, Quote and Depth held on one symbol, each update reaches each mode.
  Once a symbol's book has arrived, Depth subscribers hear every update with
  it.

### Subscriptions and connections

- A subscribe is answered symbol by symbol, in your broker's OpenAlgo web
  words: an unknown symbol, a depth or mode your broker does not offer, an
  exchange it does not stream, or a full feed. You no longer get a success
  for a symbol that never streams, and the answer always comes before the
  symbol's first prices. Flow, the sandbox and strategies get the same
  answer.
- Unsubscribing answers success only once your broker has stopped streaming
  the symbol. If the broker refused, or the connection dropped first, the
  symbol stays subscribed, the answer says so, and unsubscribing again
  retries. A symbol listed twice in one unsubscribe keeps its subscription
  if the broker refused, and an answer that comes after the wait is still
  honoured. Asking again while the broker has not answered waits for that
  answer instead of reporting success.
- One slow or refused subscribe no longer holds up other apps' subscribes
  or the sandbox's prices, and an app waiting on its own subscribe is not
  disconnected for being silent.
- Live prices are spread over several connections to your broker, as
  OpenAlgo web does: up to 1,000 symbols per connection and 3 connections.
  Brokers with tighter limits keep to them: HDFC Sky 300 per connection,
  Upstox and HDFC Securities two connections, and one session for 5paisa,
  Flattrade and the XTS brokers. A connection opening or reconnecting
  affects only that connection's symbols, and a deep book's own connection
  reconnecting clears only those books.
- A symbol watched at 5 levels in one app and 20 in another streams 20
  levels, and goes back to 5 when the 20-level app lets go. A 20- or 50-level
  book that does not start, is refused or stays silent (Dhan: 30 seconds) is
  served from your broker's 5 levels, and says so. A deep book from before an
  unsubscribe, or from a connection that has gone down, is never shown as
  current.
- A strategy or scalping stop whose subscribe was partly refused streams what
  the broker accepted, and letting go no longer stops a symbol another app
  still holds.
- A Flow Depth node reads the traded price, not 0, on brokers that send the
  book and the price separately, and a book with no price no longer answers
  an LTP or Quote node.
- A symbol subscribed while the broker is still confirming the login is no
  longer sent to the broker twice (Kotak, Fyers, Firstock and others).
- Before a logout, broker switch or quit, OpenAlgo signs off from the
  broker's feed the way OpenAlgo web does (Dhan, Motilal, Groww, IIFL
  Capital).
- Health shows where your order updates come from, which subscriptions are
  still being set up or released, and each feed connection with its symbols,
  and warns when any one connection has stopped streaming.
  When a broker ends the feed because too many apps stream on your login,
  Health says so in the broker's words, and prices return as soon as an app
  reconnects, without logging out.

### Brokers

- Zerodha: currency (CDS) prices are in rupees; index frames carry the
  exchange time and the change.
- Angel: market depth carries the circuit limits.
- Upstox: frames carry Upstox's own time stamp, the closing-auction fields,
  open interest in Quote, and book levels without an order count of 0.
- Dhan: the previous close and the day's close are told apart; previous OI
  and the day's OI range are carried; a 20-level book no longer shows the
  sum of its visible levels as the day's totals; an exchange Dhan does not
  stream is refused with Dhan's words; the 51st 20-level book is refused;
  the day's OI range stays between updates; prices arrive as the tick Dhan
  sent (954.1, not 954.0999755859375).
- Dhan (Sandbox): streams simulated prices every second, as OpenAlgo web
  does. They are not market prices; the Select Broker card, the Broker
  Configuration page and the user guide say so.
- Fyers: best bid and ask, circuit limits, the exchange time and
  `update_type`; the token is the exchange's; 50-level depth carries the
  levels it holds and its own feed time.
- Delta Exchange: ticker updates refresh market depth and carry the best bid
  and ask; nothing from before a reconnect is shown as current.
- Nubra: frames carry Nubra's own time; Depth on an index is refused as on
  OpenAlgo web; an emptied book clears the best bid and ask, and a book that
  arrives before the first price still reaches Depth.
- Kotak: market depth shows only the levels Kotak sent; quotes carry OI and
  the exchange's percent change; order updates retry the other login format
  after 10 seconds, and market data retries an unanswered login after 15.
- Sahi: Quote and Depth carry the circuit limits; F&O carry OI in Quote and
  stocks and indices no longer show an OI of 0; a connection limit waits as
  OpenAlgo web does, then asks you to close other Sahi streaming apps; an
  expired session asks you to log in.
- Groww: LTP carries open, high, low, previous close, volume and traded
  value; depth carries the best bid and ask under OpenAlgo web's names.
- IndMoney: quotes carry the best bid and ask, OI and its change and
  IndMoney's own time; Depth is refused as on OpenAlgo web, and the /trading
  chart, depth panels and Place Order dialog fall back to the quote and say
  IndMoney does not stream market depth; order updates for orders placed
  outside OpenAlgo carry the order book's id.
- HDFC Sky and HDFC Securities: the exchange's time and trade time in
  milliseconds, circuit limits in depth, no index zeros; HDFC Securities
  stops prices and asks you to log in when HDFC ends the session, and a
  mode change no longer drops and re-adds the symbol at HDFC.
- 5paisa: best bid and ask in Quote, whole prices as 5paisa sends them, and
  market depth with only the levels 5paisa sent; a partial update no longer
  turns volume, last quantity or the buy and sell totals into 0.
- Samco: indices stream from the first subscribe; best bid and ask in Quote;
  market depth waits for Samco's first book.
- Tradejini: circuit limits in market depth, a future's OI in Quote, and the
  change as Tradejini sends it.
- mStock: the exchange time and circuit limits; an index's order flow where
  mStock sends it.
- Motilal: market depth starts with the first real book level, with circuit
  limits; LTP carries the day's volume. Where a cash share and an F&O
  contract share Motilal's code, the second is refused with the reason,
  because Motilal's packets cannot tell the two apart; OpenAlgo web shows one
  instrument's prices as the other's. A symbol you let go frees its code at
  once, even during an outage, and one you still hold keeps it for as long as
  you hold it.
- Definedge: best bid and ask and previous and total OI in Quote; circuit
  limits and the 52-week range in depth; order updates start only after
  Definedge accepts the session.
- Arrow, Rupeezy, Paytm Money, Pocketful and IIFL Capital: circuit limits,
  the 52-week range, best bid and ask, change and OI where each sends them;
  Arrow's order updates find the symbol from the instrument token.
- Pocketful: Depth shows the real last price and carries the average price
  as `average_price`, instead of showing the average as the LTP. A Depth
  subscription now streams Pocketful's quote data beside the book, and
  `/api/v1/depth` returns the last price too. Changing between Quote and
  Depth changes only the stream that differs.
- Paytm Money, IIFL Capital and Pocketful: before an instrument's first
  trade, frames leave out `ltt` instead of showing the time the update
  arrived. Firstock and AliceBlue do the same until a connection has sent a
  trade time.
- Shoonya, Flattrade, Zebu and TradeSmart: a feed that keeps answering but
  stops sending prices is reconnected after three minutes, once prices have
  been flowing; frames carry Noren's own percent change, the feed time, the
  trade time, circuit limits and the 52-week range; prices arrive even when
  a frame leaves out the exchange.
- CompositEdge, 5paisa XTS, IBulls, IIFL, Jainam, RMoney and Wisdom: a
  price-only update no longer blanks the rest of the quote; Depth 20 on NSE
  and NFO streams twenty levels; a session the server ends while the
  connection stays open is reconnected; RMoney's other message layouts
  stream; Jainam and RMoney depth arrives without a message code; RMoney's
  emptied book clears wherever its message carries it. A subscribe the
  broker refuses is answered as refused, with the broker's reason, including
  one made before the feed has connected; one refused symbol in a batch no
  longer stops the others, and after a reconnect only what the broker refuses
  is dropped, listed on Health. Changing a symbol's mode takes the new stream
  before letting go of the old one, so a refused change leaves the stream you
  had and says so, and another app's prices never stop.
- Firstock: prices start reliably after login, and invalid book levels no
  longer replace a good book.
- AliceBlue: market depth shows each level's order count; order updates show
  MIS, CNC or NRML; the order feed retries five times before saying it is not
  enabled.
- Order updates polled from the order book (5paisa, Samco, Groww) show a
  market order's price as 0.0 and a rejection reason only for a rejected
  order.

### Security

- The database engine is upgraded to SQLite 3.54.1 (RUSTSEC-2026-0459), and
  the MCP library to 3.9.0 (RUSTSEC-2026-0462).

### Known limitations

- Sound alerts and native notifications (issue #222) and the Sahi sign-in
  with TOTP API keys (issue #220) are not in this release.
- Some broker behaviour can only be confirmed during market hours with a
  real login (for example what an empty HDFC book list means, or how XTS
  shapes a nested quote); OpenAlgo follows OpenAlgo web there, and the
  remaining checks are listed in docs/port/feed-live-checks.md. Pocketful's
  documentation does not say whether its two streams can run on one
  instrument; Depth on Pocketful depends on that and is among those checks.

### Maintenance

- When many things were being saved at once, a save could fail with "database
  is locked", on Windows most of all. A save that is waiting now gets its
  turn.
- Live market data, and the answer to each subscribe and unsubscribe, are now
  tested broker by broker against OpenAlgo web's own handling of the same
  broker messages, and every difference is recorded with its reason and the
  decision that allows it
  (docs/port/feed-parity-matrix.md). A release is refused while any
  difference has no decision behind it.

## 1.0.6

OpenAlgo web's November broker fixes. Live prices from thirteen brokers now
leave out a value the broker's feed does not carry instead of showing 0, so
an app that works out the change against a previous close of 0 no longer
shows the whole price as the change. Also: Kotak, Shoonya, Dhan, CompositEdge
and RMoney fixes, a Live strategy that stays with the broker its first order
went to, Historify history at session opens, the Chrome Plugin and Excel
Add-in on the Download page, and every open code-scanning alert fixed. If you
run 1.0.5, OpenAlgo offers this update in the app; choose Update when no live
strategy or active workflow is running.

### Live market data

- The WebSocket feed leaves out a quote field your broker's feed does not
  carry, as OpenAlgo web now does, instead of sending 0. A 50-level Fyers or
  20-level Dhan book that arrives before the symbol's first quote carries its
  price, totals and levels only. Frames also carry the names each broker's
  OpenAlgo web adapter uses beside the usual ones: `last_trade_time` (Sahi,
  Kotak, Fyers, Dhan, Upstox, mStock, Samco, 5paisa) and `percent_change`
  (Fyers, Kotak, Definedge, Tradejini, 5paisa) (marketcalls/openalgo#2376).
- Sahi: Quote and Depth no longer show open, high, low, previous close,
  average price, last quantity or order book totals as 0. Sahi's live feed
  does not carry them, so they are left out, and an index no longer gets a
  made-up trade time (marketcalls/openalgo#2376).
- Fyers: market depth carries the full quote and Fyers' own order book
  totals, and a book that arrives before the first quote is sent again,
  complete. A value Fyers did not send is left out instead of 0, and indices
  no longer show a trade time, volume or open interest of 0
  (marketcalls/openalgo#2376).
- Kotak: the first prices before a full quote no longer show open, high, low
  and volume as 0, and there is no trade time before the first trade. Market
  depth shows the whole book Kotak sent, without levels the exchange had
  already removed. NIFTY and NIFTY50 both stream, and BSE currency
  derivatives (BCD) now stream at all (marketcalls/openalgo#2376).
- Dhan: a quote's close is the previous day's close all session, as Dhan
  sends it when you subscribe. After the market it no longer becomes the
  day's own close, and until Dhan has sent it the close is left out instead
  of shown as 0 (marketcalls/openalgo#2377).
- Upstox: quotes keep every value Upstox has sent instead of dropping open,
  high, low, average price and totals to 0 between ticks. The close is the
  previous day's close, volume is the day's traded volume, and market depth
  carries the full quote. Moving a symbol between LTP and Quote no longer
  drops it from the feed for a moment (marketcalls/openalgo#2377).
- Groww: index prices (NIFTY, SENSEX and others) now stream live. A quote
  shows what Groww has sent and leaves out the rest instead of zeros.
  Subscribing to MCX, NCO, CDS or another exchange Groww does not stream now
  says so (marketcalls/openalgo#2341, #2377).
- Zerodha: index quotes in Depth mode no longer show open interest as 0, and
  a tick always carries the mode its packet was sent in
  (marketcalls/openalgo#2361).
- Definedge: a quote also takes Definedge's depth feed, so open, high, low,
  previous close, last quantity, trade time and the book totals arrive even
  when the first quote came without them. A value Definedge has not sent is
  left out instead of shown as 0 (marketcalls/openalgo#2383).
- mStock: the last trade time is the full packet's own, and it is left out
  before the first trade instead of showing when the quote arrived
  (marketcalls/openalgo#2383).
- Tradejini: quotes no longer show total buy and sell quantity as 0 before a
  depth book has come. Market depth refreshes with every price change and
  waits for the price before showing a book (marketcalls/openalgo#2383,
  #2341, #2359).
- Samco: live prices carry the exchange's last trade time, not the time
  OpenAlgo received them, and leave it out when Samco sends none. Average
  price and total buy and sell quantity appear once Samco sends them, a total
  of 0 included, instead of showing 0 before. A price for one segment is
  never shown under the same code on another (marketcalls/openalgo#2396,
  #2397).
- 5paisa: live prices and market depth no longer mix up two instruments that
  share a scrip code (NSE and BSE, or cash and F&O). Market depth shows the
  latest open, high, low, close, volume, average price and trade time. An
  open-interest update no longer shows a quote with volume 0, and a missing
  trade time is left out instead of shown as now (marketcalls/openalgo#2396,
  #2397).
- HDFC Sky: circuit-limit and open-interest updates no longer blank the live
  price, OHLC and volume. After a reconnect or a new subscription, nothing
  old is shown until the first full quote (marketcalls/openalgo#2396, #2397).
- Flattrade, Shoonya, Zebu, TradeSmart: live market data keeps reconnecting
  through a long network outage, as it already did; OpenAlgo web's Flattrade
  gave up after about seven minutes, and tests now pin it here
  (marketcalls/openalgo#2324).

### Brokers

- Shoonya: the last candle of each day in 3-minute to 4-hour history is right
  again. Shoonya folded the next morning's pre-open price into it when a
  request spanned several days (marketcalls/openalgo#2343, #2360).
- Kotak Neo: holdings show the right symbol, margin errors show Kotak's
  reason, and the average price uses the decimals Kotak gives. A delivery
  position carried overnight is valued at what it cost, from Holdings, and a
  position still valued at the previous day's settlement says so in the
  position book (`average_price_basis`) (marketcalls/openalgo#2365, #2367).
- Dhan: a login is accepted only for the account Dhan confirms it belongs
  to, and an access token is accepted from the login form, never from a link
  (marketcalls/openalgo#2337).
- CompositEdge and RMoney: a login for another account than your market data
  keys is refused, and RMoney's account is confirmed with RMoney itself
  (marketcalls/openalgo#2337).
- Tradejini: the instrument download no longer fails on Tradejini's new ETF
  group. Indices are typed EQ, and BCD, which Tradejini does not list, is no
  longer offered. Charts load again for contracts whose history held a bar
  outside its own high and low, and bars missing a price are dropped instead
  of drawn at 0 (marketcalls/openalgo#2341, #2359).

### Strategies

- A Live strategy that started before you logged in to your broker now stays
  with the broker its first order went to. A login to another broker while a
  Live strategy still trades elsewhere is refused, with what to stop first
  (marketcalls/openalgo#2337).
- A pending strategy stop says "Stop requested" once, not every few seconds,
  and a stop or target hit while OpenAlgo cannot reach the strategy's broker
  is recorded once (marketcalls/openalgo#2337).

### Historify

- Scrolling back on a Historify chart at 3-minute, 5-minute, 15-minute or
  1-hour bars loads older history again; it stopped at the first bar of a
  session (marketcalls/openalgo#2358, #2310).

### Download page

- The Download page lists FastScalper, the Chrome Plugin and the Excel
  Add-in, each with what it does, how to install it, its download and what
  it needs from OpenAlgo (an API key and this app's address). The OpenAlgo
  Desktop card says new versions arrive as an update in the app, and links
  to the release page for installing on another computer.

### Security

- Select Broker no longer shows text taken from its address. After a failed
  broker login OpenAlgo keeps the reason itself and shows it once, only in
  the browser session that came back from that login, so a link someone else
  made cannot put words on the page (marketcalls/openalgo#2337).
- Every open code-scanning alert is fixed (eleven, all in Flow). None was a
  leak: ten were test code that the scan was not leaving out, and one was a
  variable named after CPython's that the scan reads as an encryption value.
  A check now refuses a scan setting that would leave out app code.

### Fixes

- Windows: when Windows has reserved the app's port (Hyper-V, WSL, Docker),
  the start page now says so and tells you to pick another port such as 5001
  and update your broker app's redirect URL. The troubleshooting guide shows
  how to check.
- Select Broker shows a failed broker sign-in at the top of the page when
  that broker has no card; before, it was not shown at all
  (marketcalls/openalgo#2337).

### Maintenance

- Tauri 2.12.5, uuid 1.29 and webpki-roots 1.0.11 (which follows Mozilla's
  root store), and the CI tooling updates.

### Documentation

- The API reference covers Sector Rotation (`/api/v1/sectorrotation`, served
  since 1.0.4), what a 502 "may have been placed" answer means and when to
  check the order book, and how a GTT OCO behaves on each broker (on Angel
  One it is two separate rules). The WebSocket pages say which fields can be
  absent. The Tools chapter lists all 17 tools.

### Known limitations

- The Windows reserved-port message covers the app's own port; the market
  data feed's port (8765) still shows the general "could not open the port"
  message in that case.
- Upstox market depth levels still carry `orders: 0`, where OpenAlgo web now
  leaves the key out.
- HDFC Sky streams up to 300 instruments per connection; past that, the
  desktop does not yet tell you.
- Sound alerts and native notifications (issue #222) are planned for 1.0.7.

## 1.0.5

Flow arrives: build trading workflows on a canvas at `/flow`, run them now,
on a schedule, on a price alert, on an order update or from a TradingView or
other webhook, and import or export the same JSON as OpenAlgo web. Every one
of the web's 61 node types is here, checked against recordings of OpenAlgo
web's own Flow engine, and the Agent can now build and save workflows for
you. Also from OpenAlgo web: Fyers market depth fixes and a newer AI model
list for the Agent. If you run 1.0.4, OpenAlgo offers this update in the
app; choose Update when no live strategy or active workflow is running.

### Flow

- The Flow editor at `/flow` (Profile menu, Flow Editor): drag nodes from
  the palette, wire them, set each node in its panel, save, and run with
  Run Now. The run log shows every step; a failed run keeps its log.
- 61 node types, as on OpenAlgo web: orders (Place, Smart, Split, Modify,
  Cancel, Cancel All, Close Positions, Basket, Options, Multi-Leg Options),
  market data and account (quotes, depth, history, indicators, option chain,
  symbols, expiries, holidays, timings, books, funds, margin, strategy P&L),
  conditions and logic (position, fund, price, variable and time checks,
  AND, OR and NOT gates, variables, maths, delays, Wait Until), alerts
  (Telegram, WhatsApp, HTTP request) and live prices (subscribe and
  unsubscribe).
- Triggers: schedules (interval, once, daily, weekly, in India time), price
  alerts, order-update watches and webhooks. Active triggers come back when
  OpenAlgo starts.
- Webhooks reach OpenAlgo through the built-in ngrok tunnel at
  `/flow/webhook/<token>`, and the editor shows the tunnel's address while it
  is on. A secret is always required, repeated wrong secrets lock the
  webhook for a while, there is a rate limit, and secrets never reach a log.
  A plain-text TradingView alert works with the secret in the address.
- In analyzer mode every order a workflow places goes to the sandbox.
- Import a workflow exported from OpenAlgo web, and export one back; exports
  never carry your API key or webhook secret.
- The Agent can check a workflow and save it to Flow (validate_flow,
  save_flow), always saved inactive, with the flow-builder skill and the full
  workflow format to read.
- Signed out, nothing runs: webhooks are refused and each schedule, price
  alert or order watch that fires is recorded as skipped. Signed in with no
  broker logged in, workflows run; a step that needs the broker stops with
  "Broker session is not available or has expired".
- Quitting or restarting for an update names the workflows that are active
  or running.

### Fixes to OpenAlgo web's Flow

These behave differently from OpenAlgo web on purpose; each is tested.

- Close Positions for one symbol closes only that position; the web closed
  every open position.
- Basket stop-loss rows keep their trigger price, and lower-case basket
  symbols work.
- A condition inserted on a wire continues from its true branch, so the
  order after it runs only when the condition holds.
- Fund Check, Position Check and Price Condition stop when they cannot read
  a real value instead of deciding on zero.
- Schedules: Once runs at its time and then stops, Daily keeps to its days,
  and every time is India time on any computer.
- Time windows, time conditions and Wait Until accept `{{variables}}` and
  stop with a clear message when one does not resolve.
- An AND/OR/NOT gate with fewer inputs wired than it is set for is refused
  at import and activation.
- Bar Offset on weekly and monthly charts skips the week or month still in
  progress; an indicator with no value on the latest bar says so.
- HTTP Request reaches only public addresses (Tailscale and other 100.64
  ranges included), never follows a redirect and reads at most 5 MB.
- Stock options declared on NFO or BFO are priced from the stock.
- The custom-leg editor keeps a `{{variable}}`'s case so it resolves.
- Validation errors always come in the same order.

### Market rules

- Index freeze limits from Monday 2 November 2026 (NSE circular
  NSE/FAOP/77189): NIFTY 1,800, BANKNIFTY 900, FINNIFTY 1,800, MIDCPNIFTY
  2,800, NIFTYNXT50 600 and NIFTYFPI 8,500, down from the October limits.
  The symbol, search and option symbol lookups show them, and scalping exits
  go out in whole lots within them (a NIFTY exit in orders of 1,755, 27 lots
  of 65). A limit you set on the Freeze Quantity page still wins
  (marketcalls/openalgo 8e4241127).
- Diwali Muhurat trading on Sunday 8 November 2026 runs 14:20 to 15:30 IST,
  with NFO and BFO to 15:40 and NSE commodities (NCO) included, as the
  exchanges published it. Earlier builds held an estimate of 18:00 to 19:15
  (MCX to 00:15); the app moves an estimate still in place to the published
  session when it starts, and keeps a session you set on the Holidays page.

### Brokers

- Fyers: market depth shows the last traded price, not a price halfway
  between the best bid and ask, and indices in depth mode no longer show
  made-up order book levels (marketcalls/openalgo#2318, #2323).

### Security

- A browser tab or login from before the daily 03:00 IST session end can no
  longer read your API key or keep receiving live updates, even in the
  seconds before the app signs it out (marketcalls/openalgo e2bdd061e).
- follow-redirects is updated to 1.16.2 for a high-severity advisory
  (GHSA-mrwp-f3q8-3g9p). The app's pages never used it: it is listed by a
  library they use, for servers only.

### Agent

- The model list includes the newest ChatGPT plan, OpenAI and Anthropic
  models (LiteLLM 1.106.6 catalogue).
- Approve and Reject on an approval card stay greyed out until the Agent's
  reply has finished. A click a moment earlier did nothing and showed
  nothing; OpenAlgo web has the same gap.

### Fixes

- A first start on a new data folder no longer logs "database is locked".

### Known limitations

- Schedules run while OpenAlgo is open; a run more than 60 seconds late,
  including one that fell due while OpenAlgo was closed, is skipped, as on
  OpenAlgo web.
- Python Strategies (`/python`) and the pandas backtesters stay on OpenAlgo
  web.
- Indicator timestamps written day-first (`11-02-2025`) or with month names
  are refused rather than guessed.
- The run log lists a result's fields in alphabetical order; OpenAlgo web
  lists them in the order its code built them.

## 1.0.4

The Agent arrives: ask about your account and the market in plain words, on
the `/agent` page or in the Assistant panel of the `/trading` terminal, on a
model you choose. It reads OpenAlgo's own data, draws charts, computes 127
indicators and asks for your approval before every order. Also from
OpenAlgo web: a new broker, Sahi; the Sector Rotation tool; every chart on
openalgo-charts 2.6.9; and fixes for Dhan, Angel, Groww and RMoney. Links
to web pages now open in your browser. If you run 1.0.3, OpenAlgo offers this update in the
app; choose Update when no live strategy is running. On a Linux `.deb`
install, download the new `.deb` from the Releases page: the notice's link
did not open before 1.0.4. The update sets up the Agent's storage in your
data by itself, after its usual backup; nothing else changes until you set
up a model.

### The Agent

- Open it from the profile menu, Agent. Set up a model first in Admin,
  Agent Config. The Agent works through your OpenAlgo API key, so generate
  one on the API Key page if you have none.
- Models from OpenAI, Anthropic, Ollama on your own computer, any
  OpenAI-compatible server (LM Studio, vLLM and similar), and other
  providers by their prefixed model name, such as `gemini/`, `groq/`,
  `deepseek/`, `mistral/`, `xai/` or `openrouter/`. Test checks a model
  before you use it, and each answer shows the tokens used and an estimated
  cost.
- A ChatGPT Plus or Pro plan: sign in once in Agent Config, and `chatgpt/`
  models run on your plan instead of API credits. The sign-in page opens in
  your browser.
- Model keys and the ChatGPT sign-in are kept encrypted in OpenAlgo's data
  on your computer, never in a file, and are never shown again once saved.
- It answers from OpenAlgo's own services: quotes, depth, history, option
  chains, Greeks, symbols and expiries, funds, the order, trade and position
  books and holdings. In analyzer mode it reads your sandbox account.
- In the chat it draws price charts with indicators, open interest, gamma
  exposure, the volatility surface, combined premium and option payoff, and
  live quote cards.
- 127 technical indicators, computed inside OpenAlgo with the same results
  as OpenAlgo web's `openalgo.ta`, and a scan of up to 15 symbols on a
  condition such as RSI below 30.
- Attach up to four images or text files to a question; images need a model
  that reads them.
- Web search, switched on per question: DuckDuckGo with no key, or Tavily or
  Perplexity with yours. Only words from your own question are sent to the
  search, and a daily limit applies.
- OpenScript: ask for a study or strategy and the Agent writes it, then
  saves it to your `/trading` scripts once you approve, never over a
  compiled script.
- Voice: with an OpenAI key used only for speech, talk to the Agent from
  the microphone button. Your chosen model still writes every answer, with
  the same tools and limits.

### Orders from the Agent

- Trading is off until you turn on "Allow the agent to place, modify and
  cancel orders" in Agent Config. Then every order, modify, cancel and close
  stops on an approval card that states it in plain words ("Buy 10 SBIN on
  NSE, intraday (MIS), at market."), and nothing is sent until you choose
  Approve. An approval left for 10 minutes expires and nothing is placed.
- Trading safety, in Agent Config: a kill switch that stops every Agent
  order, also engaged while its file exists so you can stop the Agent
  without opening OpenAlgo; limits on orders per conversation, quantity,
  order value, distance from the last price and share of your funds;
  allowed exchanges, products and symbols; a duplicate-order window;
  analyzer mode only; and whether cancel-all and close-all are allowed. The
  limits are checked again after you approve and hold across a restart.
- Orders follow OpenAlgo's mode: in analyzer mode they go to the sandbox,
  and in Semi-Auto an approved order waits in Action Center for you to
  place it.
- A smart order sends exactly the order you approved. If your position
  changed in the meantime, nothing is sent and the Agent tells you.
- Every order the Agent sends carries the strategy name OpenAlgo Agent.
  Each order call, your decision and its result are kept in an audit record
  that stays when you delete the conversation.
- With voice, an order asked for by voice can be approved by voice for 30
  seconds; an order asked for on screen is approved on screen only.

### The Assistant panel in `/trading`

- Assistant, last on the right rail, opens a chat about the chart in front
  of you: it reads the symbol, interval, visible bars, indicators and your
  drawings.
- It marks levels, trend lines and zones, finds patterns, and adds or
  removes indicators. It never changes the chart's symbol, and clearing what
  it drew never removes your own drawings.
- Orders from the panel use the same switch, limits and approval card as
  `/agent`.

### Compatibility with OpenAlgo web

- Sector Rotation, in Tools: every NSE sector index, or your own list of
  stocks and indices, on a four-quadrant map against a benchmark, daily or
  weekly, with trails; also through the API, as on OpenAlgo web. A port of
  marketcalls/openalgo b7cdc028e, 3e37288e0 and 91e35d9fb.
- When the connection to your broker drops after an order was sent,
  OpenAlgo no longer reports the order as failed: it says the order may
  have been placed and to check the order book before placing it again.
  Zerodha orders are looked up in the order book by their tag
  (marketcalls/openalgo#2305).
- The scalping terminal, Option Greeks, P&L Tracker, Straddle Chart,
  Straddle PnL, the Health Monitor and the chart test page draw with
  openalgo-charts, as `/trading` does (marketcalls/openalgo#2297,
  marketcalls/openalgo#2298, marketcalls/openalgo#2299,
  marketcalls/openalgo#2300, marketcalls/openalgo#2301,
  marketcalls/openalgo#2302, marketcalls/openalgo#2303), and the older
  chart library is gone (marketcalls/openalgo#2304).
- Every chart moves to openalgo-charts 2.6.9: Renko, range bar, line break
  and point and figure bricks carry the volume traded while they formed,
  higher-timeframe studies warm up across weekends and holidays, and OHLC
  bars widen as you zoom in (marketcalls/openalgo 583852ba4).

### Brokers

- New broker: Sahi (marketcalls/openalgo#2320), contributed by Kalaiviswa
  (#213). Save the API key and secret on Broker Configuration, then click
  Login with Sahi; approve the key in Sahi's API Dashboard once each
  trading day first. On NSE, BSE, NFO and BFO: orders, smart orders, close
  all and cancel all, the order, trade, position and holding books, funds,
  margin, quotes, depth, history, and the live feed with LTP, Quote and
  5-level Depth.
- Sahi accepts orders only from a static IP registered on your Sahi
  account, so register the internet address this computer's traffic leaves
  from. MCX and NCOM contracts are not loaded: Sahi's API does not trade
  them.
- Dhan: an index's intraday chart loads after the close on every interval.
  Dhan adds a flat bar after the close to index history, which stopped the
  30-minute chart; it is now dropped (marketcalls/openalgo#2308).
- Dhan: index rows are typed EQ with no expiry, and every NSE index and
  Dhan's 17 BSE indices take their standard names
  (marketcalls/openalgo#2306).
- Angel: modifying an SL or SL-M order moves its trigger price. Before, the
  modify answered success and the trigger at Angel stayed where it was
  (marketcalls/openalgo#2279).
- Groww: the live feed no longer drops and reconnects without end after it
  connects (marketcalls/openalgo#2312).
- RMoney and the other Symphony XTS brokers: a smart order finds an open
  position that the broker lists without an instrument id, instead of
  reading it as flat (marketcalls/openalgo#2292).
- XTS brokers and Samco: their log lines never carry your broker
  credentials, and every build now checks it (marketcalls/openalgo#2313,
  marketcalls/openalgo b06c14d29).

### Fixes

- Links to web pages open in your browser. Since 1.0.0, the release page
  in the update notice and every other link to a web page did nothing in
  the OpenAlgo window.
- Log report pages and the Telegram and WhatsApp statistics no longer hold
  up live price handling when several are open at once.

### Maintenance

- Rust 1.99.1 and Tauri 2.12.4. Several tests that failed the release
  checks at random now wait for what they check.

### Known limitations

- Flow (`/flow`) is not in 1.0.4; it is planned for 1.0.5. Use OpenAlgo web
  for it until then.
- The Agent writes OpenScript, not Python strategies as OpenAlgo web's
  Agent does.
- Models on Amazon Bedrock, SageMaker and Google Vertex AI are not offered.
- Web search with no key goes through DuckDuckGo, which turns requests
  away at busy times; the Agent then says it could not search. For search
  you can rely on, add a Tavily or Perplexity key in Agent Config.
- No external data server is offered to the Agent yet, as on OpenAlgo web,
  so Agent Config has no External data section.
- Voice needs a microphone connection in the OpenAlgo window. On a Linux
  system whose web view has none, the microphone button says so; use voice
  from Chrome or Firefox at OpenAlgo's address instead.
- The MCP server for Claude Desktop and Claude Code still computes 27
  indicators; it moves to the Agent's 127 in a later update.

## 1.0.3

A built-in ngrok tunnel for TradingView, Chartink and GoCharting alerts,
steadier Kotak and INDmoney market data, API answers brought in line with
OpenAlgo web, and screens that say what the desktop really does. If you run
1.0.2, OpenAlgo offers this update in the app; choose Update when no live
strategy is running.

### Built-in ngrok tunnel

- Paste your ngrok authtoken and your free ngrok domain in Profile, Broker
  tab, Server Configuration, turn on Enable Ngrok Tunnel, and TradingView,
  Chartink and GoCharting alerts reach OpenAlgo Desktop with nothing else to
  install.
- The tunnel always opens on your one ngrok domain, never on a random
  address, so the webhook addresses you paste into TradingView, Chartink and
  GoCharting never change. Host Server URL becomes `https://<your domain>`.
- It opens when you sign in, closes when you sign out or quit, reconnects by
  itself, and its status says what is wrong: the authtoken, the domain,
  another ngrok agent already using the domain, or no internet.
- Only the API, the strategy and Chartink webhooks and MCP are reachable
  through it. The OpenAlgo pages and their login stay on your computer, and
  a broker's sign-in redirect that arrives through the tunnel is passed back
  to OpenAlgo on your computer.
- With the tunnel on, the broker sign-in address is
  `https://<your domain>/<broker>/callback`, as on OpenAlgo web: register it
  with your broker, or keep a fixed local address on Broker Configuration.
- If Enable Ngrok Tunnel was already on, the status asks for your authtoken
  and domain; nothing changes until you add them.
- Strategy webhook URLs show your Host Server URL instead of 127.0.0.1.

### Market data

- Kotak: live prices no longer pause and reload when the market is quiet.
  The feed keeps its connection alive like OpenAlgo web and replaces a dead
  one within 40 seconds.
- Kotak: the option chain, order window and market depth move with every
  price update, not only when the order book changes.
- INDmoney: switching a symbol between quote and depth no longer interrupts
  its prices.
- Dhan, Samco, IIFL Capital and Nubra: quiet feeds stay connected instead of
  reconnecting every minute and a half.
- Health page: a new Broker Feed Connections card shows each broker feed's
  state, how often it reconnected and why.

### Compatibility with OpenAlgo web

- API rate limits count each endpoint on its own, as on OpenAlgo web: ten
  orders and ten cancels in the same second are no longer refused together.
  Option Greeks and WhatsApp alerts are limited to 30 a minute, as on the
  web.
- When your broker's rate limit would make a request wait more than 10
  seconds, OpenAlgo answers "too many requests" with a sentence telling you
  to try again in a few seconds, and nothing is sent to the broker.
- History from Historify works with just your API key, before you log in to
  your broker.
- In Semi-Auto, API tools can no longer switch analyzer mode; switch it in
  the app.
- The instruments CSV shows a crypto contract's exact lot size (0.0001), as
  the JSON answer does.
- Strategy API: the events filter accepts every event kind OpenAlgo writes,
  and a strategy whose run cannot be read reports an error instead of
  looking stopped.

### Screens

- Up and Down arrow keys move through the chart watchlist in the trading
  terminal and load each chart (#198).
- Profile, Broker, Server Status shows what is really running (the app, the
  market data server, the broker feeds, order checks and health checks) and
  what to do when a part is down.
- A Semi-Auto order placed from the chart or an order ticket says it is
  waiting for your approval in Action Center, instead of showing an error.
- The FAQ lists all 37 brokers, Rupeezy included.
- The Remote MCP, two-factor and TOTP screens no longer mention restarts,
  backup codes or password resets the desktop does not have.

### Health, monitoring and security

- Health Monitor: a strategy exit or stop that waits more than 15 seconds to
  be placed raises an alert, which clears itself once the exit is placed.
- Traffic Monitor: the Error column of the CSV export says why a request was
  refused, for example "Invalid openalgo apikey" or the missing field.
- Security: the Repeat Limit help says it applies to the bans you enter on
  the Security page; automatic bans always expire.

### Chartink, Telegram and P&L Tracker

- Chartink alerts read BUY, SELL, SHORT or COVER from the alert name, as the
  Chartink pages say, and still from the scan name.
- Chartink bulk import accepts the example header line and tells you how many
  stocks were added.
- Telegram's Rate Limit setting now works: alerts above it wait their turn
  and arrive in order.
- P&L Tracker shows today's MTM as a percentage of your sandbox capital in
  analyzer mode, or of your account margin when live, instead of a fixed
  1,00,000.

### Brokers

- Fyers loads NSE debt, warrant and InvIT series into the symbol master, and
  Angel drops non-tradable bond and index rows, types its index rows EQ and
  names the SENSEX 50 index SENSEX50, as Zerodha does. A port of
  marketcalls/openalgo#2280, contributed by Kalaiviswa (#207).

### Reliability

- OpenAlgo Desktop no longer fails to start when the computer is very busy
  at launch; it waits for its databases instead.
- Strategy pages and the strategy API no longer hold up live price handling
  while a long history loads.
- Strategy fills recovered from the broker's order book no longer pause
  price handling when the database is busy, and they reach each strategy in
  the order the broker reported them.
- On Linux, OpenAlgo returns memory it no longer uses to the system every
  minute, so its memory grows about half as fast through a trading day.

### Maintenance

- Dependency updates (React Router 8.5, Vite 8.3.5, Biome 2.6.2, Tauri CLI
  2.12.4, tokio, rmcp and others). Dependabot now waits 7 days after a
  release before proposing it, as OpenAlgo web does (marketcalls/openalgo
  24d81412b), and holds DuckDB at 1.x until Historify moves to DuckDB 2.0 as
  a planned upgrade.
- The release checks no longer fail at random: four tests that raced their
  own timers now wait for what they check, and a slow Ubuntu mirror fails
  its step with the cause instead of stalling the run.

### Known limitations

- Kotak positions do not yet carry OpenAlgo web's carry-forward valuation
  marker in the position book.
- AliceBlue and Angel market data keep their 1.0.2 keepalive until it is
  checked against live accounts.

## 1.0.2

Safety fixes from an independent production audit of 1.0.1: strategy stops
that see every price, orders that cannot split or switch between Live and
Sandbox on the way, scalping stops and order tracking that keep working
while OpenAlgo's database is busy, and a Health page that never shows a list
it could not read as empty. If you run 1.0.1, OpenAlgo offers this update in
the app; choose Update when no live strategy is running.

### Strategy stops and targets

- Every streamed price is checked against a strategy's stops, targets and
  trailing stops as it arrives. Under heavy market data 1.0.1 combined
  waiting prices, so a trailing stop could miss the price that should have
  exited it.
- An exit closes only the position it was decided for: a leg that re-entered
  meanwhile (a webhook flip) keeps its new position.
- Leg exits decided while a strategy stop is waiting are placed after it when
  the stop could not place its own orders, instead of being dropped.
- Reading prices never waits on OpenAlgo's database: a slow read for one
  strategy no longer delays the prices of the others.
- Health shows "Strategies with exits waiting" and "Longest exit wait", and
  warns when a decided exit has waited more than 15 seconds to be placed.

### Orders

- A split order is counted before any part of it is built; one that would
  need more than 100 orders is refused at once, as on OpenAlgo web.
- An options order, single or multi-leg, goes wholly to Live or wholly to
  Sandbox, decided once when it starts; switching analyzer mode while it is
  being sent no longer splits it between the two.
- A multi-leg options order whose leg got no definite answer from the broker
  says so in its reply, and an Action Center approval in that state stays
  unconfirmed, across a restart too. The remaining legs are still sent, as
  on OpenAlgo web.
- A GTT quantity that is zero, negative, blank, fractional or larger than
  any exchange accepts is refused on every exchange, from the GTT page's
  modify as well.

### Scalping, order tracking and OpenScript

- Scalping stops keep being checked while OpenAlgo's database is busy, and
  saving one stop's exit no longer holds up another stop.
- When the scalping stops cannot be read, OpenAlgo tries again and tells you
  after three failures, instead of silently not watching a stop you just
  saved.
- A scalping exit that would need more than 100 orders is refused with an
  alert and the stop stays managed, instead of sending hundreds of orders
  from a wrong position size.
- Order tracking keeps an order unconfirmed when the records it needs cannot
  be read, instead of treating it as settled.
- An OpenScript live run trades with the inputs it started with. A start
  whose saved parameters cannot be read is refused with the reason, instead
  of running the script's default quantity and risk.

### Health page

- A card that could not be refreshed keeps what it last showed, marked with
  when it was read; a list that was never read says so instead of looking
  empty. Unconfirmed orders no longer disappear after one failed refresh.
- Each figure updates as soon as it is read; a read that stalls is given up
  after 8 seconds and marked.
- A WARN or FAIL stays visible after a failed refresh, and times from an
  earlier day show their date.
- Market data skipped by a slow reader counts since OpenAlgo started, so a
  reconnect no longer hides it, and market depth is included. Database
  growth is shown over the last day.

### Security

- An API key is never read back from the window's browser storage,
  whichever version of OpenAlgo wrote it there.

### Releases

- Updates reach you sooner: a release now ships the installers CI built and
  tested for that version, signing only their update files, in about 15
  minutes instead of 50. A published release can no longer be changed by a
  later run.
- Building OpenAlgo Desktop from source needs Node.js 22.23.4, 24.22.1 or
  26.12.1 or later, following OpenAlgo web (marketcalls/openalgo f3e7de829).
  The app itself ships no Node.js.

## 1.0.1

The first update after 1.0.0. It fixes the limitations listed in 1.0.0,
makes busy pages stop slowing the app's handling of market ticks, and shows
more of the app's own health. If you run 1.0.0, OpenAlgo offers this update
in the app; choose Update when no live strategy is running.

### Windows

- OpenAlgo starts on a Windows PC that has never had Microsoft's Visual C++
  runtime installed. 1.0.0 stopped there with "MSVCP140.dll was not found";
  the app now carries that runtime inside it. A 1.0.0 that does not start
  cannot offer the update: download the 1.0.1 setup program and run it over
  1.0.0, which keeps your data.

### Order safety

- Delta Exchange: a smart order with a fractional target position is decided
  in exact quantities (holding 2 with a target of 0.5 sells exactly 1.5),
  never rounded down. Everywhere else, and in sandbox mode, a fractional
  target is refused instead of rounded.
- A GTT order with a fractional quantity is refused, when placing and when
  modifying, live and in sandbox mode.
- An options split order holds back its remaining chunks after one whose
  outcome is unknown, as a split order already did; check the order book
  before sending them again.
- Options orders, options multi-order legs and GTT orders refuse a quantity
  above 2,147,483,647, as placing an order already did.

### Security

- Your OpenAlgo API key is no longer saved in the app window's browser
  storage on disk. It is kept in memory while you are signed in, and a copy
  left there by 1.0.0 is erased the first time 1.0.1 starts.
- After you generate a new API key, the books and order forms use it at once;
  before, they kept sending the old key until the window was reloaded.
- WhatsApp alerts use ctutils 0.4.5, the release that fixes advisory
  RUSTSEC-2026-0385 (encryption code whose timing could reveal secrets).

### Speed under load

- The log, traffic, health, security, diagnostics, MCP audit and analyzer
  pages read, shape and send their answers off the threads that carry the
  market data feed. With a large log open in several browsers, strategy
  decisions were lost before; now none are, with decisions in about 5 ms.
- Strategy order books and history, OpenScript deployment books, the Action
  Center, the analyzer status and the Telegram and WhatsApp statistics do the
  same, and pages that refresh the same data share one read.
- The first API call after a start, a sign-in or a new key checks the key
  off the threads that carry the market data feed, so a burst of API calls
  no longer delays the handling of market ticks.

### Health

- The Health page shows each database's size and growth, what each reader of
  a broker feed had to skip, records that could not be saved, strategy price
  counts and order tracking, and turns amber or red with a plain sentence
  when anything was skipped or lost.
- Alerts that nothing clears on its own have a Resolve button. An open alert
  shows what is wrong now, not what was wrong when it opened.
- Health and Run diagnostics count market data dropped for apps on the 8765
  feed, and the size of every database including sandbox and Historify.
- The analyzer status and the WhatsApp statistics answer "could not be read"
  when their log cannot be read, instead of showing zero.

### Accessibility and wording

- Every signed-in page passes an accessibility scan with no exceptions, in
  light and dark: clearer contrast for margin values, statuses, password
  rules, toast messages and the Tools tiles, and labels for screen readers.
- The strategies panel says what is true in the desktop: a live run is a
  hidden app window, and quitting or signing out pauses every run and leaves
  its positions. The scalping badge reads One-Click on or off.

## 1.0.0

The first release of OpenAlgo Desktop: a single-user desktop version of
OpenAlgo web for Windows, macOS and Linux, with no server to set up, no Python
runtime and no `.env` file. Everything is set inside the app.

Installers: Windows x64 (NSIS, per user), macOS Apple Silicon (M1 to M4) and
Intel (`.dmg`), Linux x64 and ARM64 (AppImage and `.deb`). Raspberry Pi is not
a supported device for the desktop app; use OpenAlgo web on a Pi.

### Compatibility with OpenAlgo web

- `/api/v1` on `http://127.0.0.1:5000` answers like the web, field for field:
  every endpoint the web documents, pinned by contract tests against responses
  recorded from a live web instance. The Python SDK, TradingView, Amibroker,
  Chartink, GoCharting, Excel and MCP clients work unchanged.
- The market data WebSocket on `ws://127.0.0.1:8765` speaks the web protocol:
  LTP, Quote and Depth modes, depth 5, 20, 30 and 50, and the order update
  stream.
- Broker redirect URLs follow the web convention,
  `http://127.0.0.1:5000/<broker>/callback`.
- The OpenAlgo web screens carried over nearly verbatim, including the
  `/trading` terminal on openalgo-charts 2.6.7 with custom intervals and daily
  study history, and Strike Profile (GEX and DEX by strike and expiry, exactly
  as on the web).

### Brokers

- All 37 OpenAlgo web brokers: Zerodha, Fyers, Upstox, Dhan and Dhan
  (Sandbox), Kotak Securities, Groww, Angel One; the Symphony XTS family
  (5 Paisa (XTS), JainamXts, CompositEdge, RMoney, Ibulls, IIFL, Wisdom
  Capital); the Noren family (Shoonya, Flattrade, TradeSmart, Zebu) and
  Firstock; Arrow, Paytm Money, Pocketful, HDFC Sky, HDFC Securities, Rupeezy;
  5 Paisa, Tradejini, Nubra, IndMoney, IIFL Capital; Alice Blue, Definedge,
  mStock, Motilal Oswal, Samco; and Delta Exchange for crypto.
- Books, trades, positions and holdings return OpenAlgo symbols for every
  broker. A broker reply that cannot be read is an error, never an empty book
  or a flat position, so close-all never reports "all squared off" while a
  segment is unread.
- Broker keys are entered in the app; several brokers can be saved and one is
  connected at a time. Sessions resume after sign-in until the daily 03:00 IST
  cut-off.
- Orders are paced at each broker's published rate; Samco, Tradejini, HDFC Sky,
  HDFC Securities, Pocketful and 5 Paisa, which publish none, at 10 a second.

### Order safety

- A placement has three outcomes: accepted, refused, or unknown. An order whose
  outcome is unknown is never sent again; it is settled from the broker's order
  book, and new entries wait until the gap in order facts is repaired.
- Strategies, OpenScript runs, scalping stops and Action Center orders are tied
  to the broker account they were opened on. An exit is never sent through
  another account, and a run reports what it holds elsewhere.
- A strategy page that loses the app's answer keeps the order pending and asks
  again with the same identity, so a lost answer never becomes a second order.
- Semi-Auto orders approved in the Action Center are followed by their run; an
  unreadable Semi-Auto setting refuses the order instead of sending it.
- Strategy ticks never wait on the database, and a deciding price is never
  lost under load. Stop-loss saves wait for a busy database instead of failing.

### Trading

- Sandbox mode (analyzer mode) mirroring the web's sandbox: 1 crore starting
  capital, margin blocking, fills from live ticks, weighted-average netting,
  T+1 settlement, MIS auto square-off, GTT and catch-up after the app was
  closed, kept in its own database.
- Strategy module and risk management with a pure risk core that passes the
  web's risk vectors; strategy webhooks for TradingView and GoCharting.
- Chartink strategies and webhooks; Action Center for Semi-Auto orders.
- The `/trading` charting terminal with custom indicators, OpenScript files and
  live OpenScript runs on the same engine as backtests.
- Scalping terminal with its risk monitor.
- Options tools: option chain, Greeks, OI tracker and range, max pain, IV
  chart, IV smile, volatility surface, GEX, gamma density, Strike Profile,
  straddle charts, strategy builder and arbitrage.
- Historify on DuckDB with download jobs, scheduler and exports.
- Playground, API key management, P&L tracker, leverage settings.

### Alerts and AI clients

- Native Telegram bot with commands, alerts and analytics.
- Native WhatsApp bot with QR and pair-code pairing and alerts.
- Native MCP server with the web's 49 tools, over stdio for Claude Desktop and
  Claude Code and over HTTP at `/mcp`; scoped tokens created on the API Key
  page, per-token limits and an audit log.

### Monitoring and settings

- Live, sandbox, security, traffic and latency logs; Health Monitor; Run
  diagnostics, including how fresh each broker feed is.
- Admin pages for freeze quantities, holidays, market timings, diagnostics
  and Remote MCP.
- Server Settings for ports, bind address and access from other devices. A
  port already in use is reported in the app with the fix, including the
  AirPlay Receiver case on macOS.

### Security

- No OS keychain on any platform. The data key is derived from your OpenAlgo
  password and unlocked when you sign in; after a restart the API, webhooks
  and MCP stay locked until you sign in.
- Broker credentials and tokens encrypted with AES-256-GCM, each bound to its
  row and column.
- Passwords and API keys hashed with Argon2id; API keys found through an HMAC
  index with a short cache.
- Signed-in user required on every non-public route; browser origins compared
  exactly; strict Content Security Policy; devtools off in release builds.
- Broker sign-in verified by single-use `state`, with account binding for
  brokers whose redirect does not return it.
- Sign-in and API key failures throttled per address; `/api/v1` limited as on
  the web.
- Logs keep API keys, tokens, OAuth codes, passwords and TOTP secrets out.

### Updates and your data

- In-app updates: OpenAlgo checks for a newer version at start and from
  Check for Updates in the profile menu, shows the release notes, and
  downloads nothing until you choose Update. The update's signature is
  checked before it is installed, and a restart that would interrupt Live
  strategies, OpenScript runs, scalping protection or open orders is
  confirmed first. macOS, Windows and AppImage copies update themselves; a
  `.deb` install is pointed to the release page.
- Your data is backed up before a new version changes it, put back if the
  new version cannot open it, and the copy is deleted as soon as the new
  version has opened your data. An older version refuses data that a newer
  one has used, and changes nothing.
- Every release is built from a commit whose full test run passed on every
  platform, including the installed app on each system and a sandbox order
  placed through the app's own window on Linux and Windows.

### Documentation

- A documentation set organised like OpenAlgo web's, in `docs/`: the user
  guide (installation to the charting terminal), the full `/api/v1` and
  WebSocket reference, the MCP tool reference, and guides for contributors.
  Start at `docs/INDEX.md`.

### Known limitations

- The installers are not yet code-signed. Windows SmartScreen and macOS
  Gatekeeper ask you to confirm the first open; the README shows how.
- Not included: the Python Strategy Host, Flow, the Agent (including the
  Assistant panel in `/trading`), and the pandas backtesters (Portfolio
  Backtester, SIP Backtester, Portfolio Analyzer). Use OpenAlgo web for them.
- Fixes coming in the next update:
  - On Delta Exchange, a smart order with a fractional target position and a
    GTT with a fractional quantity are rounded down instead of refused. Use
    whole quantities until the update.
  - An options split order keeps sending the remaining chunks after one whose
    outcome is unknown; check the order book before resending.
  - With a very long order and log history, some log and book pages can slow
    the app's handling of market ticks while they load.
  - The Health page does not yet show market-data skips, database growth or
    records not saved; Run diagnostics does.
