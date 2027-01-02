# What the web's Agent page had and the desktop's had not (2027-01-02)

The last differences between the two Agent pages, at the web's `59a10bb48`. The
web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `fb89f3e65` (#2779), the colour of the trader's own messages | yes | `src/lib/agent/userBubble.ts`, `src/components/agent/config/ColorUserBubblesRow.tsx`, the setting in `agent/settings/schema.rs` |
| `6601794f6` (#2795), one row at the top of the chat list | yes | `src/components/agent/SidebarTopRow.tsx` |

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
