# An agent file the web wrote

`web_export.zip` is what OpenAlgo web's own exporter
(`services/agent/transfer/exporter.py` at `59a10bb48`) writes for a made-up
agent, with the chats: the built-in bot and two more, a memory with an entry
that has passed, one that was replaced and one the trader asked to forget, two
learned skills with their history, three calls (one declined), two chats, a
routine, a price watch, two connectors, an uploaded skill and one changed
setting.

It was made on 2027-01-01 by that code run from a `git archive` of the commit
in a folder of its own, with an empty database, never from a running OpenAlgo.
Nothing in it is anyone's: the names, the notes, the order numbers and the
keys the exporter masked were made up for it. The times of its rows, its
version (`3.0.0`) and the time of each part of the zip were set to fixed
values, and nothing else was changed.

`src/agent/transfer/tests/export.rs` puts the same agent into the app's store
and compares what the desktop writes with this file, part by part;
`tests/files.rs` and `tests/import.rs` beside it read and import it.
