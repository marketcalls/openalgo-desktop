# The Agent's cards and charts, carried from OpenAlgo web (2027-01-01)

What the web's Agent shows in an answer at `59a10bb48` (#2746 and what
followed): the contract a bare name stands for, the last trading sessions, the
price a chart is coloured against, a card for what a data tool read, and the
reads a card makes. This page records where the desktop does otherwise and why.

## The contract a bare name stands for

`agent::tools::near_month`, the web's `near_month.py`.

- **A currency future on its expiry day.** It stops trading at 12:30 while the
  segment trades on to 17:00. The web keeps it as the near month until the
  segment closes; the desktop moves to the next month at 12:30, so a contract
  that no longer trades is not read for the rest of the afternoon.
- **How to load the instruments** is said in the app's own words (the Master
  Contract page and Force Download).

## Cards

`agent::tools::snapshot_cards`, the web's `snapshot_cards.py`. The figures are
taken out of the tool's own answer, and the card is refreshed through
`POST /agent/api/view-data` (`agent::views`, the web's `views.py`,
`view_reads.py` and `blueprints/agent_views.py`).

- **Nothing is kept between two reads.** The web keeps a read for 5 to 30
  seconds and drops the account's on every order event (#2845). The desktop
  asks the broker each time, so an account figure is never older than the order
  that changed it, also for an order placed in the broker's own app. The reads
  are limited to 300 a minute, as on the web.
- **A read that failed** is told in a sentence for a trader. The web shows the
  tool's own text, written for the model; the desktop keeps that for the log.
- **The total P&L of a positions card** is shown only when every listed row has
  a P&L. The web adds up the rows it knows, which reads as the whole book's.

## The card of a switch that is off

`agent::switches` and `agent::tools::settings_card`, the web's `switches.py`
and `settings_card.py` (#2754).

- **Three switches**: orders, orders by voice and connectors. The web also
  names a bot's, a chat app's and the commands' switches; each joins with the
  part it belongs to.
- **What a run without order tools is told** keeps the desktop's recorded
  sentence unless a switch is named. Then it is the web's shorter one, so the
  Agent points to the switch instead of saying that an order is not possible.

## Which web commit the tools are recorded from

The Agent's tool descriptions are recorded whole at the commit the Agent was
last carried from (`specs.json`). A tool whose arguments changed since, or that
is new, is recorded alone with `scripts/agent/capture_web_tools.py --ahead
<tool>` into `specs_ahead.json`, and the contract test compares it with that
recording. The next full capture makes the second file empty.

## Saving a card (marketcalls/openalgo#2613)

- The menu, the picture and the PDF are the web's (`SavableCard.tsx`,
  `cardImage.ts`).
- In the app window the file goes through a shell command, `save_card`, and
  the system's save window: the web view on macOS drops a download link
  when the app registers no download handler, and this one does not. The
  page names no path; only a PNG or a PDF with a plain name, at most
  32 MiB, is written, and only for the signed-in user on the app's own page.
- A browser opened on the app downloads the file, as on the web.

## A read as the view it fits (marketcalls/openalgo#2786, #2828)

`agent::data` and `agent::tools::show_data`, the web's `data_results.py`,
`data_table.py`, `data_shapes.py` and `tools/show_data.py`. What the web draws
of 36 reads in 456 cases is recorded by `scripts/agent/capture_web_views.py`
into `data_views.json`, and the desktop must choose the same field for field.

Not copied, because the web is wrong there:

- **Two columns for one move.** The web adds the move it works out to a read
  that has a `change_pct` of its own, and a heading without cells when it has
  no pair of prices. The desktop adds the column only when it worked the move
  out. The three recorded cases are marked `web_defect`.
- **A move beside another row's prices.** With several reads the table shows
  200 rows of each; the web puts the moves of the first rows beside them,
  which are other rows once a read has more than 200. Each move here is its
  own row's.
- **A figure past the 48th column** that was not named makes a table here; the
  web fails on it.

Otherwise different:

- A date with a two-digit year stays text. It is never read as the year 26.
- A cell or an argument that holds a secret is hidden, as in the list of tool
  calls: a view is on the screen and in the stored answer.
- A read a tool marked failed gets no label, so it cannot be drawn.

Not carried yet: the hint and the shape a connector's `connector.json` may
give, and the text tables of the chat apps. The chart side of the card is the
web's (`DataViewCard.tsx`), drawn with `@openuidev/dashboard-library`.

## The libraries that draw a view

`@openuidev/intelligent-ui-library`, `@openuidev/dashboard-library`,
`@openuidev/react-components` and `@openuidev/react-lang` in the web's exact
versions replace `react-ui`, `react-headless` and `react-lang` 0.2. They are
loaded when a view or a card is drawn, and on no other page.

- **Cards of 1.0.4 to 1.0.16** were written for the old library, whose parts
  have other names and arguments. The web has no such cards; the desktop draws
  them itself (`StoredCardViz.tsx`, `storedCards.ts`), the charts with the
  dashboard library. Every component the old version taught is in
  `fixtures/stored-cards.json`, and a part that cannot be drawn is shown as its
  words under a sentence that says so.
- **The library's developer panel** is left out of the build
  (`openuiDevtoolsStub.ts`).
- **The library's maps** are left out of the build, see "No maps".

## No maps

The web's dashboards can draw a map of the world, or of the United States
(`GeoMap`, `PointMap`). The desktop draws neither. This is deliberate, and the
web should look at it too.

The library takes the world from `world-atlas` 2.0.2, `countries-110m.json`,
which is Natural Earth's map of who controls a place, not India's. In which
country its shapes put a place, measured with each place's position:

| Place | As shipped (110m) | 50m | 10m |
| --- | --- | --- | --- |
| Srinagar | India | India | India |
| Leh | India | India | India |
| Muzaffarabad | **Pakistan** | Pakistan | Pakistan |
| Gilgit | **Pakistan** | Pakistan | Pakistan |
| Skardu | **Pakistan** | Pakistan | Pakistan |
| Aksai Chin | **China** | China | China |
| Shaksgam valley | **China** | China | China |
| Tawang | **Bhutan** | India | India |
| Itanagar | India | India | India |
| Walong | India | India | India |

India's own maps show all ten in India. A finer file of the same package does
not help, so a map needs another source, one that follows the Survey of India.

What the desktop does instead:

- `render_ui` refuses both parts, in any view, with "it draws a map, and
  OpenAlgo Desktop shows none", and says to rank the places with Leaderboard or
  list them in a Table. Two of the 808 recorded programs draw a map (a value
  below zero in a `PointMap`); they are the declared difference in
  `openui::tests`, refused here for the map itself.
- The guides and the list of parts name no map, and say what to draw for
  countries, states and cities. `show_data` has eleven shapes, none of them a
  map.
- A map that reaches the page all the same is one line, "Maps are not shown in
  OpenAlgo Desktop.", above its places, ranked with their figures
  (`MapRows.tsx`).
- `world-atlas`, `us-atlas`, `topojson-client` and the map parts are not in the
  built files. A build that would hold them, or a copy of such a file, fails
  (`vite/viewLanguage.ts`, `viewMaps.test.ts`).

Looked at as well: the four OpenUI packages hold no flag and no other picture
with borders. The icons a view may use include `flag`, `globe` and `map-pin`,
which are line drawings without a country. Plotly is built with lines, bars,
candles and surfaces only, so it has no map either. What cannot be checked is an
outline the model draws by hand with `Svg`; the guide tells it not to.

## What a view may read (marketcalls/openalgo#2746, #2888)

`agent::views`, the web's `services/agent/views.py`, `view_reads.py` and
`view_shapes.py`. Every read the web's server answers is there, with the web's
names, arguments and answers: quotes, multi_quotes, depth, history, intervals,
expiries, symbol_search, option_chain, option_greeks, oi_by_strike,
combined_premium, positions, holdings, order_book, trade_book and funds.

- **Nothing is kept between two reads.** The web keeps an answer for 5 seconds
  to 10 minutes and drops the account's at an order event.
- **A missing open interest is null**, in `oi_by_strike`, `option_chain`, the
  Agent's own `get_option_chain` and `plot_open_interest`. The web takes the
  zero of `/api/v1/optionchain` for a reading and adds it to the totals and
  the put-call ratio. The public answer is unchanged: the Agent marks its own
  request inside the app, and a client cannot.
- **A connector's tools** (`mcp:<connector>/<tool>`) are read too, with stricter
  rules than the web's: see "A connector's tool in a view" in
  [agent-connectors-2027-01-01.md](agent-connectors-2027-01-01.md).

## Views the Agent puts together (marketcalls/openalgo#2746, #2888)

`render_ui` and `read_ui_guide` (`agent::tools::openui`), the check before a
view is shown (`agent::openui`, the web's `openui_spec.py`,
`openui_spec_dashboard.py`, `written_figures.py` and `web_sources.py`), and
the page's side (`OpenUiViz.tsx` and what it imports, the web's files). What
the web answers to 808 programs, 336 shown and 472 refused, is recorded by
`scripts/agent/capture_web_view_checks.py` into `openui_checks.json`, and the
desktop must answer each with the same words.

Different on purpose:

- **Every check runs in the app**, without a JavaScript engine: the program is
  read by a parser of its own, which stops at 64 levels. Every node and every
  letter it makes is paid for from one budget before it is made, so no program
  can hold the app up or fill its memory. The web counts steps only: a text
  joined to itself by name reaches gigabytes within its limit.
- **The page has a limit too** (`vite/viewLanguage.ts`): the library works the
  program out again with what was read and picked. A pass over it has a fixed
  amount of work and five seconds, and no text it joins grows past 20,000
  letters. The web has no such limit.
- **A missing figure stays missing** in what a view works out
  (`vite/viewLanguage.ts`). The language counts it as 0 in every sum,
  average, comparison and calculation, and the total of a read that failed is
  0. The web does not see it, because its chain has zeros where the desktop has
  a gap. The dashboard library does the same in a table's totals, a waterfall
  and a funnel; those and the charts of shares say what is missing.
- **Small text on a dashboard is darker** (`dashboardTheme.ts`): the web's muted
  ink is 3.8 to 1 on a white card, where small text needs 4.5. A list without
  a label has a name for a screen reader.
- **zod does not try `new Function`** as it loads. The app's policy refuses it,
  and the attempt was reported on every page with a view.
- **A view of a bot** reads with that bot's account and tools. The web asks
  the same of its own registry.
- **An unpaired surrogate** (`\ud800` alone) in a program is read as the
  replacement character, where Python keeps the half.

Not carried: the sentence of the web's prompt that asks the model to draw on
purpose, which the desktop's older chat section already says.

## Views in a chat that goes on (#2598, #2604, #2610, #2821)

How the views above meet the tool directory, messages sent into an answer,
summaries, fresh starts, the quick model and bots
([agent-chat](agent-chat-2027-01-01.md), [bots](bots-2027-01-01.md)).

Different on purpose:

- **What was picked in a view stays when a message is taken into the answer.**
  The page then draws the views of the part written so far anew, under the
  stored answer. On the web the candle size or expiry the trader had picked is
  back at its first value, and is not stored. Here it goes over and is kept
  (`OpenUiViz.tsx`). A fix for the web: `useKeptState` forgets a pick when the
  view is unmounted while the answer is still being written.
- **The line under a view says when the account was the sandbox's**, "Positions
  (sandbox)". The web's line says "Positions" for both, and nothing else on a
  view the Agent put together tells them apart, while a bot can trade in the
  sandbox with OpenAlgo Live.

As on the web:

- `render_ui`, `read_ui_guide` and `show_data` are sent whole, never behind
  `describe_tools` and `call_tool`; `call_tool` with one of their names draws
  nothing and says that there is no such tool behind it.
- An answer shows four `show_data` views and four charts, counted over the
  messages taken into it. Of `render_ui` each stored part keeps its first
  eight, so a message taken in begins a new count.
- A page opened before a message was taken in may be cited after it. One of an
  earlier answer has to be opened again.
- The quick model keeps the view tools. It has no order tool.
- A view above a summary or a fresh start reads and keeps picks as before. In
  the chat of a deleted bot it reads as the built-in bot, in the mode OpenAlgo
  is in: a view that read the sandbox for its bot reads the Live account then.

With every question the model is sent 6,074 characters for views: 2,879 of the
prompt and the three tools (`render_ui` 894, `read_ui_guide` 523, `show_data`
1,778). Before this part it was 11,659, as the prompt held a whole reference. A
guide is 43,000 or 44,000 characters and is read only in an answer that draws.
