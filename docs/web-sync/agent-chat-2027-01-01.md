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
