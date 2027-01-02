# What the web's Agent page had and the desktop's had not (2027-01-02)

The last differences between the two Agent pages, at the web's `59a10bb48`. The
web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `fb89f3e65` (#2779), the colour of the trader's own messages | yes | `src/lib/agent/userBubble.ts`, `src/components/agent/config/ColorUserBubblesRow.tsx`, the setting in `agent/settings/schema.rs` |
| `6601794f6` (#2795), one row at the top of the chat list | yes | `src/components/agent/SidebarTopRow.tsx` |
| `701f3032f` (#2864), the column of 55rem, the model's menu and the page on a phone | yes | `src/pages/agent/AgentChat.tsx`, `src/index.css`, `src/components/agent/ModelPicker.tsx` |
| `303d84780` (#2750), a chat begun beside the chart goes on in the Agent page | yes, stricter | `src-tauri/src/agent/conversations/store/beside_chart.rs`, `src/components/trading/AgentPanel.tsx`, `src/components/agent/TradingTag.tsx` |
| `4aea8bc6b` (#2669), a new bot sets itself up | yes, but the bot only proposes | `src-tauri/src/agent/bots/setup/`, `src-tauri/src/agent/tools/bot_setup.rs`, `src/components/agent/SetupCard.tsx`, `src/components/agent/viz/SetupProposalCard.tsx` |
| the charts of the usage page, on the dashboard library | yes | `src/lib/agent/usageCharts.ts`, `src/components/agent/config/UsagePanel.tsx` |

## The colour of the trader's own messages

On by default, as on the web: a shade of the bot's colour, with dark or white
text, whichever reads. An update colours them too, for there is no stored value
to keep. An import shows a file's value and does not offer it, which is the
web's rule for every setting it does not name (`show_tool_calls` is the other).

## The top of the chat list

The web's file as it is. New bot and Archived bots stand at the foot of the list
and scroll with a long one, pinned, and are gone while a search shows what it
found. What a search finds still opens a chat again when the message is not among
those loaded (the web only scrolls), and still names OpenAlgo for a question it
asked itself.

## A chat begun beside the chart

Stored as on the web: a chat of the built-in bot (`surface` chat) with
`opened_on` = `trading` (migration 179). What a turn may do hangs on the page it
is asked on, never on that mark. Where the desktop is stricter than the web:

- a message typed on one page waits for an answer of its own while the other
  page's answer is written (`held` = `page`); the web steers it in;
- a message of the panel in a chat that was not begun there is refused already
  when it is queued;
- an approval given beside the chart never hands the chart's tools to an answer
  that was asked for in the Agent page.

Search marks what was said in such a chat with the same word as the list does.
The panel is named Agent, as on the web; it was Assistant here until now.

## A new bot sets itself up

The card of five jobs, "Something else", the chat marked as the setup one
(`setting_up`) and when setup is refused are the web's. What the bot may do
there is not. The web's bot writes its own name, description and instructions
with `profile_update`, and the trader reads afterwards what it wrote. Here the
bot has one tool, `propose_setup`, which the web does not have:

- It saves nothing. It draws a card with each part whole, and the trader saves,
  changes or leaves out each one (`POST .../conversations/{id}/setup`, a route of
  the signed-in trader's that no tool reaches). The change is the trader's in the
  bot's history.
- It can propose two things the web's cannot: which tools the bot keeps, of those
  it has, and one automation at a set time, which is offered no orders.
- It has no word for orders, trading, the sandbox, a model, a connector or a tool
  the bot has not.
- It is there only in an answer to what the trader typed in that chat, and only
  until the bot has instructions; taking those away again does not bring it back.
- The card says so where the chat has read text from outside, where the bot has an
  uploaded skill on, and where it holds something from an imported file.

A bot without its memory tools is offered setup too: the web refuses it, because
its `profile_update` is one of them. The jobs' words are the web's, "Writing and
testing strategies" among them, although the desktop's bots write OpenScript and
flows and no Python.

The proposal is kept with its chat (migration 180) and goes with it. An export
does not carry it, and an imported chat is never a setup chat.

## The page's column, and the page on a phone

The answers and the message box stand in one column of 55rem. Below 768 pixels
the list is above the conversation and the model's menu is in the message box;
every `max-md:` rule of the web's `AgentChat.tsx` and `ConversationSidebar.tsx`
is here (a row's own are in `BotSection.tsx`). The model's menu has no engines,
pinned models or sign-in rows, which the desktop does not have. `.check-pop` of
the web's stylesheet is not carried: no page of the web uses it.

## The usage page's charts

They were drawn with Plotly while the dashboard library was not in the desktop.
They are the web's now, file for file, and a chart that cannot be drawn leaves
its table, as there.
