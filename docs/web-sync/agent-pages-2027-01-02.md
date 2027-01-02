# What the web's Agent page had and the desktop's had not (2027-01-02)

The last differences between the two Agent pages, at the web's `59a10bb48`. The
web's commits:

| Commit | Carried | Where |
| --- | --- | --- |
| `fb89f3e65` (#2779), the colour of the trader's own messages | yes | `src/lib/agent/userBubble.ts`, `src/components/agent/config/ColorUserBubblesRow.tsx`, the setting in `agent/settings/schema.rs` |

## The colour of the trader's own messages

On by default, as on the web: a shade of the bot's colour, with dark or white
text, whichever reads. An update colours them too, for there is no stored value
to keep. An import shows a file's value and does not offer it, which is the
web's rule for every setting it does not name (`show_tool_calls` is the other).
