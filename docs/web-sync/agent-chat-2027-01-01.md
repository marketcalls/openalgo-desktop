# The Agent's chat, carried from OpenAlgo web (2027-01-01)

Where the desktop's chat does otherwise than the web's `/agent` at `59a10bb48`,
and why. The requirements are FR-AI-61 and FR-AI-160 onward in
[agent-and-mcp.md](../prd/agent-and-mcp.md).

## What counts as the trader's words (#2608)

A web search, a page address, a chart's caption and a connector's call may
carry only words the trader wrote. The answer to a question card is stored as
the web stores it, a `Q:` line with the Agent's question and an `A:` line with
the answer for each.

- **The Agent's question does not count.** The web counts the whole message. A
  page the Agent has read could make it ask a question that holds any words,
  and the trader's "Yes" would have made them the trader's. The questions are
  taken out of the turn's message, of a message sent into an answer or waiting
  for its end, of a question resumed after an approval, and of the earlier
  messages a later turn may take words from (`agent/words/said.rs`). This is
  done before redaction, which leaves no lines.
- **The question still tells a secret.** "What is your password:" is not the
  trader's text, but it says what the answer is. Each answer is redacted alone
  and after its question, as it was asked and as the name of what follows, and
  a word counts only when it passes each time. The web redacts the message as
  one text, in which the answer's own `A:` is what follows "password:".
- The conversation's title, the search and an export show the message as it is
  stored: nothing takes words from them.

## What cannot be seen (#2608, #2736)

One list (`agent/reordering.rs`): every character Unicode calls default
ignorable, with line and paragraph ends, annotation marks, control characters
and the empty Braille pattern. A test holds it to Unicode's own table. The web
has a list for the reading order's marks only, and uses it for what is saved.

| Where | What happens |
| --- | --- |
| A script or a workflow to be saved | Refused, and the approval card writes each one out, as before |
| A question's text, its header, labels and descriptions | Taken out; a question keeps its line breaks. Two labels that look the same are one option |
| The trader's words | Taken out, before redaction, so a key with one inside is known as a key |
| The chart's symbol, indicator names and texts in the prompt | A space, as for every other character that is not printable |
| A page's address | Refused |

Decided on purpose:

- **Joiners (U+200C, U+200D) stay where they shape the letters beside them**,
  which ordinary words need: beside a virama in the Indian scripts (half
  letters in Hindi and Marathi, chillus in Malayalam, ya-phalaa in Bengali,
  Sinhala), and after a letter in the joined scripts (Urdu, Persian, Arabic).
  Between two other letters a joiner changes nothing, so it counts as unseen.
  What that leaves is in
  [known-residuals.md](../security/known-residuals.md).
- **An emoji keeps its joiners and its selector**; elsewhere a selector counts
  as unseen.
- **Tags are taken out everywhere**, although the flags of England, Scotland and
  Wales are written with them and then read as a black flag. Tags are what a
  hidden text is written in.

## Long chats (#2586, #2610, #2783)

The summary's instructions, its place in the system prompt, when one is due and
what of a turn it is written from are the web's word for word
(`tests/fixtures/agent/compaction.json`, recorded with
`scripts/agent/capture_web_compaction.py`). What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| A fresh start | Begins a new session under the chat | Keeps the session; the line alone decides what the model reads | The orders a chat may place are counted by its session, so the web's count begins again at zero. An edit above the line also brings the earlier turns back by itself |
| Its undo | Until the app is restarted | Until a message follows, also after a restart | Follows from the same |
| A summary while the chat is edited, deleted or signed out | Goes on, and after an edit is kept with what was edited away | Is stopped, and never kept | It costs money, and a question edited away must not come back in it |
| A summary on a full month | The limit is asked for questions only | None is written past the limit; the 80 percent notice is left for the next question | It is a model call as any other |
| A question card waiting for the trader | A summary may be written behind it, and then the card has no buttons any more | None is written by itself; one asked for leaves the card and the waiting messages as they are | The card is the chat's last word |
| An approval that has expired | Blocks a summary and a fresh start | Does not | It can no longer be given |
| Compact while an answer is written | The page alone refuses | The server refuses too | Another window may ask |
| Messages sent into an answer | Count as questions of their own | Count with the question they were sent into | A turn is summarised whole |
| The closing tag of the summary in a message | The exact text is broken | Every spelling of it is | So that text in a message cannot leave the block |
| Retry on an answer a summary follows | Not offered | Offered; the summary goes with the answer it replaces | The answer is still the chat's last |

Left out with the engines, which are not decided yet: an engine's own summary of
its session, and its line in the chat. `/compact` and `/context` are two words
the message box answers itself, not the web's commands.

## The line under an answer and its steps (#2779, #2762, #2618)

The phrases, the order in which a phrase is chosen, the two gaps and the words of
each step are the web's. What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| An order with no clear answer from the broker | "Place order did not go through." | "Place order may or may not have gone through", with what to check | It may be at the broker, and "did not go through" invites a second one |
| An order still on its way when the answer is stopped | Nothing is said | The same as above | The same |
| A rejected order while the steps show | Its step reads as completed and folds into "3 steps", and nothing else is said | The step reads as failed and stands alone, and the line with the reason shows too | The trader must see it |
| The reason | The text the model reads, with the guard's code ("[kill_switch]") and what only tells the model what to do ("Do not call the tool again") | Without either | A trader reads it |
| An approved call whose tool was switched off before the trader approved | Nothing is said | It is said to have failed, and why | The trader approved it and would take it as sent |
| The same call again and again | Quotes the call: `get_quote(symbol="INFY")` | Says the step as the line does | No tool names in a trader's text |
| A message sent into an answer | The line goes on | The line begins again | What follows is a new answer, whose page knows nothing yet |
| The shimmer of the phrase | Never moves: two animations stand on one element, and only the last counts | Moves, and is plain text in Windows' contrast themes | What the web meant |

Left out: "Waiting for your approval" and "Waiting for your answer" (an answer
ends at either here, so nothing is running to say it under), the two silence
limits (an answer ends after 15 minutes and a page stops waiting after 5), the
marks for a call that only loaded a tool's details, was misnamed or declined, and
a command's output as it comes (all from engines, which are not decided yet), and
a connector's own view and media (with the connectors).

A chat's row with waiting messages says how many, with the step while it answers
and in place of the time when it does not, as on the web.

## The quick model (#2596, #2609, #2611)

The rules for what is a simple question and which model is the quick one are the
web's, with its cases as tests. What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| Tools of a quick answer | None that orders; one that saves a Flow or a script, or acts in a connector, still asks | None that always asks for an approval first. It remembers for its bot, and asks where any answer would ([bots-2](bots-2-2027-01-01.md)) | The quick model reads and explains; it changes none of the trader's orders, scripts or flows |
| A message sent into a quick answer | Goes into it, so "Buy 10 SBIN" is read by a model with no order tools | Waits for an answer of its own | It was written for the model the trader chose |
| A quick model that cannot be used (its key is gone) | The message is refused | The chosen model answers | The trader never chose the quick one for this message |
| A question in another script | Simple, whatever it asks: the word lists are English | Stays on the chosen model | "Buy" and "write" are not seen in it |
| An answer that took a message in | Only its last part says whether a tool ran | The whole answer does | A question after an answer with tools stays on the chosen model |
| The prompt of a quick answer while Trading is on | Says that Trading is disabled | Adds that this answer alone has no order tools, and how to ask for an order | The model would tell the trader to switch on what is on |
| The warning that the spend limit is close | Stored with the answer | The same, since this change; it was lost when the chat was opened again | |

The web names the quick model of an engine too; the desktop has no engines.

In the chat of a bot the order is the web's: the quick model belongs to the model
the chat runs on, which is the one picked for the question, else the chat's own,
else the bot's, else the default. So a bot with a model of its own is answered by
the fast one of that provider, within the bot's tools, and only while the trader
has the quick model switched on. The line that this answer alone has no order
tools is left out where the bot may place none anyway.

## Fewer words with every question (#2598, #2754)

`describe_tools` and `call_tool`, what is sent whole, each line and every answer
of theirs are the web's (`scripts/agent/capture_tool_directory.py` records them).
With every switch on, a typed chat's tools take 29 percent fewer characters. What
the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| A tool behind the list called by its own name | "The requested tool does not exist" | It runs, checked as any other | A chat from before the change shows its model such calls, and the Flow skill names one; nothing that asks the trader first is behind the list |
| `validate_flow` | Behind the list | Sent whole | The Flow skill is in the desktop's prompt from the start and names it; on the web no skill is until the trader turns one on |
| A call the list cannot place (no such tool, an order) | A failed step | No step, as for every other unknown tool here | The same answer to the model either way |

## The chat's own bot

What starts by itself in a chat runs as the chat's bot (`agent/follow_ups`,
`agent/long_chats`). What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| A message that waits when its bot is deleted | Asked by the built-in bot, in whose list the chat then is | Stays with the reason until the trader sends it | The built-in bot may trade, and Live, where the deleted one could not |
| A message that waits when its bot is archived, or cannot be read | Not asked, and put back in the list without a word | Not asked, and the list says why | The trader must know what to do |
| A message for a chat that was given to another bot while its answer runs | Goes into that answer | Waits for an answer of the chat's own bot | The running answer has the tools of the bot that began it |

A summary runs on the bot's model but has its own instructions and no tools, as
on the web. A bot that is changed, not deleted, while its answer runs: a message
taken in goes on with the answer's tools, and every approval reads the bot again.

## The model menu (#2657, #2814)

The menu, its pages, what is suggested and searched, the order of a vendor's
models, the two routes and their sentences are the web's. What the desktop does
otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| Engines on this computer | An AI each, with a sign-in, a safety test and a model typed by hand | Not listed | The desktop has no engines |
| The key of the `litellm` kind, used by a model at an address of its own | Offers every model of the provider that model names | Offers the trader's own models only, as the web does for OpenAI and Anthropic | That key may be the other server's; a picked model would send it to the provider |
| A provider this app cannot reach (Bedrock) | Its models are offered | Only the trader's own row, if any | A picked one could only be refused |
| The provider's name | Made from the prefix ("Together ai") | The name the settings page shows ("Together AI") | One name for one provider |
| The button's name for a screen reader in a bot's panel | "Model X, thinking Auto. Change either." | "Model X. Change it." | Thinking is a row of its own there, and may be set |
| Two picks of one model at once | The second one is refused by the store and then finds the first one's row | Both read and add in one transaction | The same result |
| Where it stands | In the chat's header, below 768 pixels in the message box | In the message box | The header belongs to the bots' part of this port |

## Tables in an answer (#2746)

Carried over whole: what counts as a figure or a change, when a table stacks,
its sources, Copy and CSV. What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| A cell that starts with a full-width `=`, `+`, `-` or `@` | Written as it is | Led by an apostrophe like the plain signs | Some spreadsheets read the full-width signs as the plain ones |
| A cell of a few hundred spaces | Read for seconds to minutes on every render (`FIGURE` has five `\s*` in a row), so a stored chat freezes each time it opens | Read at once | A web defect: an answer carries text from web pages. Measured: 250 spaces 3.5 s, 500 spaces 22 s |
| An answer with a long run of `[` | Each is read to the end of the answer (`MARKDOWN_LINK`): 29 s over 100,000 | Read once | The same defect in the search for the sources |
| A cell with its own quotes, `"=1+1"` | Copied as it is; a spreadsheet unquotes it when it is pasted and runs it | The sign is looked for past spaces and quotes | A web defect |
| A formula after a separator inside a cell, `a;=1+1` | Left as it is; it is a cell of its own where the list separator is a semicolon | Each piece between commas, semicolons, tabs and line breaks is led by an apostrophe where it starts a formula; figures stay as written | A web defect. Quoting the cell does not help: a quote in the middle of a field is only a character |
| A copied cell that starts with a quote | Written as it is, so the paste reads on into the next cells | Quoted whole | The columns stay in their places |
| The CSV's name | The browser's date and time | The day in India, as every other export here | One way to name an export |
| Green and red | The chart theme's | The ones of the cards in the same answer | They come from one constant; the views part of this port changes it for both |
| Copy when the browser refuses the clipboard | Nothing happens | The older way is tried | `src/lib/clipboard.ts`, shared with the settings |

## Attachments (#2612, #2615, #2835)

What a file is taken for, what a Word, Excel or zip file reads to, the limits on
its length, which models read a PDF and that a PDF is sent on its own question
only are the web's, with its cases as tests (`test_agent_documents.py`,
`test_agent_pdf_attachments.py`, `test_agent_connector_call_size.py`). The
archive is read with `zip`, its XML with `quick-xml`; both were in the lock file
already. What the desktop does otherwise:

| What | The web | The desktop | Why |
| --- | --- | --- | --- |
| A part that would unpack to more than 16 MB, or all of them to more than 48 MB | Unpacked until the limit or until the text is long enough | Refused by the sizes the archive states, before anything is unpacked; a part that holds more than it states is damaged | The cost is known before it is paid |
| How tightly a part may be packed, parts that share their bytes, elements nested in each other, the time in all | No limit | 200 times (from 1 MB on), none, 256, ten seconds | Each lets a file of a few kilobytes keep a processor busy |
| A DOCTYPE or an entity | Refused, with those words | Refused; the reason says to save the file again from Word or Excel | The trader can act on it |
| A part in UTF-16 | Read | Refused with the way out | Word and Excel write UTF-8 |
| A number format of many thousand brackets | Searched in the square of its length (`_FORMAT_NOISE`), so one part can hold a worker for hours | Cut at 255 characters, Excel's own limit, before it is searched | A web defect |
| Reading a file | On the request's thread | On the pool for blocking work | A large workbook holds no other request up |
| A PDF of an earlier question | Left out each time a question is sent, and kept in the store | Taken out when its answer has ended | The same for the model; the chat's file does not grow by every PDF |
| A PDF on the ChatGPT plan | Sent by LiteLLM's bridge | Sent in the same form by the plan's own request | It was left out before this change, as every part that is no text or image was |
| A PDF for an engine on this computer | Claude Code reads one | Left out | The desktop has no engines |
| A link to a PDF (`web_fetch`) | The reader without a key says to download and attach it (#2617) | Left to the trader's search provider | That reader is not part of this port's chat work |
