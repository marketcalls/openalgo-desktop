# Data-folder upgrades: backup, restore, downgrade refusal (REL-02)

Not in the web, which upgrades its database in place with its own migration
scripts. The code is `src-tauri/src/db/upgrade.rs`, called through
`AppState::open_upgrading` from the desktop app's start and from
every `openalgo-server` command that opens the data.

## What happens at start

`data-version.json` in the data folder records the version that last opened
it. A version records itself after the backup and before it opens the
stores (NEW-REL-06, 2026-10-20), so once a newer version may have changed
the data an older one is refused, also after a crash mid-migration. A record
that cannot be written stops the start with nothing opened or changed (the
start-up page says so); a failed upgraded open puts the old record back with
the stores.

| Recorded | This copy | What happens |
| --- | --- | --- |
| nothing, no stores | any | a new folder: record, open |
| nothing, stores present | any | from before versions were recorded: back up, record, open |
| an older version | newer | back up every store, record, open (migrations run), delete the backup |
| the same version | same | open (any leftover backup is deleted) |
| a newer version | older | refused: nothing is opened, migrated or written |

The stores are `openalgo.db`, `logs.db`, `sandbox.db` (copied with `VACUUM
INTO`), `historify.duckdb` with its `.wal`, and the key files `vault.json`,
`vault.next.json`, `secrets.dat` (copied byte for byte while nothing has
them open: the app start takes `data-folder.lock` first, so a second running
copy is refused before it reads anything). A backup is built in
`backups/.partial-<name>/` and renamed into place only once complete, so a
crash mid-backup leaves nothing that counts as a backup, and the live stores
were only read.

## Decisions from the security review (2026-10-15)

The background review of the first REL-02 commit raised four candidates.
Each was traced against the code; the decisions:

1. **Retention past a deletion: held, fixed.** Backups kept the last three
   copies of `openalgo.db` and the key files. Encrypted broker keys and
   tokens, the API key, the TOTP secret and the password hash survived there
   after the trader forgot a broker, logged out, regenerated the key, changed
   the password or reset the account.
   - Two fixes were possible: purge or rewrite every backup on each of those
     actions, or keep backups only until the upgrade is confirmed good.
   - **Chosen: a backup lives only for the start that made it.** It is
     deleted as soon as the upgraded open succeeds; this happens on every
     successful open, so leftovers of earlier starts go too. It is also
     deleted right after an automatic restore, when the folder equals it.
     Account reset empties `backups/` as well.
   - Why: a purge on every deleting action must find every such action now
     and in the future (KEY-01's "start fresh" and forgotten-password
     resets, forgetting a broker, logout's broker revoke, password and TOTP
     changes). Missing one leaks. Rewriting copies of encrypted databases
     also needs the keys. A backup that never outlives a successful start
     needs neither, and nothing the trader deletes while the app runs can
     be in a backup, because no backup exists then.
   - The one exception is a backup that could not be put back after a
     failed migration. It is kept and named on the start-up page, because it
     is then the only good copy of the data. The app has not run since it
     was made, so it holds nothing the trader has deleted since. A later
     start that fails again and puts its own backup back removes only that
     one, so this copy is not lost; the next successful open deletes it.
   - Second line (follow-up of 2026-10-15): a successful start that cannot
     delete a backup (on Windows another program, such as a virus scanner
     reading the new files, can hold one open) logs it and goes on, so a
     leftover could sit in `backups/` while the app runs. Every action of
     the review's list therefore also empties `backups/`
     (`upgrade::purge_backups`): forgetting a broker
     (`BrokerConfigService::forget`), every broker sign-out, logout's
     included (`BrokerAuthService::revoke_held`), a password change
     (`AuthService::set_password`), a fresh start after a forgotten
     password (`AuthService::start_fresh`, KEY-01) and account reset
     (`AuthService::reset_account`). This is not the primary
     guarantee (a new deleting action that forgets the call still has no
     backup to leak into after a normal start); it only closes the
     leftover case.
   - Cost: OpenAlgo offers no way back to an earlier version's data. The
     user guide says to keep a copy of the whole folder made by hand.
   - Tests: `no_backup_outlives_a_successful_open`,
     `an_upgrade_backs_up_every_store_before_the_open_then_deletes_the_backup`
     (unit), `an_upgrade_backs_up_every_store_and_keeps_no_copy_once_open`
     and `no_backup_survives_a_deleting_action` (integration: a leftover
     planted while the app runs is gone after each of the four actions).
2. **Restore resurrecting revoked state: partly held, fixed.** The
   automatic restore already ran only for a failed open, immediately, from
   the backup made at that same start. That backup is the state the old
   version left, so it cannot bring back anything revoked since. The user
   guide, however, offered a manual restore of an older backup. That would
   bring back a revoked broker session, an old API key, or an old password
   hash and vault (a leaked password would unlock again).
   - The manual path is gone. Backups no longer outlive a start (1), and
     the guide now says to keep a whole-folder copy by hand.
   - `db::upgrade::restore` is private: the only caller is `open_data`,
     right after the failed open, with the backup that same start made. No
     command, route or later start can put an older copy back.
   - The SEC-05b revoke marker (`broker-revoke.pending`) is not a store, so
     a restore never removes it, and nothing in `AppState::open` reads or
     clears it (the session poll and sign-in do, after the open), so a
     failed open cannot have consumed it either.
   - Tests: `a_failed_migration_puts_every_store_back_from_that_starts_backup`.
     An older planted backup is never the one restored, and the revoke
     marker survives (unit and integration).
3. **Permissions: partly held, fixed.** Folders were created and then set
   to 0700, and files were set to 0600 after copying. `VACUUM INTO` created
   its file with SQLite's default (0644 under umask 022) until then; the
   enclosing 0700 folder kept other users out, but the file itself was
   readable. Now every folder is created 0700 and every file 0600 from its
   first byte: the `VACUUM INTO` target is created owner-only and empty
   first, the DuckDB and key files are streamed into owner-only files, and
   so are a restore's staging files and the folder lock. On Windows every
   folder and file is created with the default security of its folder
   (the data folder's ACL, which is the account's own under `%APPDATA%`),
   and nothing adds an entry.
   - Tests: `backups_are_owner_only_from_the_first_byte` (Unix),
     `backups_grant_no_one_the_data_folder_does_not_on_windows` (Windows:
     every account an access entry on `backups/`, the backup or its files
     names is one the data folder's ACL names).
4. **Bounded retention and link safety: held, fixed.** Pruning kept three.
   But a `backups` that was a link was followed: making a backup chmod-ed,
   and cleanup deleted `.partial-` folders in, the folder it pointed to.
   Now `backups` must be a plain folder (a link or a file stops the upgrade
   with a trader message), and entries in it are listed without following
   links, so a link named like a backup is skipped. Removal only touches
   plain folders inside `backups/`. At most three leftovers are kept.
   - Test: `backup_cleanup_never_follows_a_link_out_of_the_folder` (Unix).

## Old lines of the AI client component (2.0.0)

Versions 1.0.4 to 1.0.16 kept the warnings and errors of the component that
speaks to the model providers in `logs.db`, table `error_logs`, as they keep
everyone's. Some of them repeat a provider's whole answer, which may quote the
model key it was sent. 2.0.0 writes none of them (`startup::log_filter`) and
removes the old ones at its first start: migration `182_remove_ai_client_lines`
of `logs.db` (`src-tauri/src/db/sqlite/monitor/ai_client_lines.rs`).

- **Which lines.** Those whose `logger` is `genai` or begins with `genai::`, the
  crate and its modules, in this case. All of them: which one quoted an answer
  cannot be told from its text. No other line is touched, one that speaks of the
  component included.
- **The bytes too.** The connection writes zeros over what it removes
  (`secure_delete`). Lines that had gone with their age before (30 days) had left
  their bytes behind, in free pages and in unused parts of pages other tables
  have taken since, so the file is then written anew (`VACUUM`,
  `ai_client_lines/rebuild.rs`) and its write-ahead log emptied. Every table of
  `logs.db` has an `INTEGER PRIMARY KEY`, so each row keeps its id.
- **In the start.** A rebuild holds every writer of the file up, and a log line
  gives up after five seconds, so it is not done later. The trader has no window
  meanwhile: 1 second at 100 MB, 2 to 3 at 200 MB, 15 to 18 at 500 MB on an M1
  laptop (Python's SQLite 3.50.4). Nothing but the order logs makes the file that
  large, as only they are kept without an end.
- **When it does not begin.** For a file over 1 GB, and without 2.5 times its size
  free beside it and 1.25 times in SQLite's folder for temporary files (or where
  that cannot be read). A later start looks again, which costs nothing. The
  server image gives `/tmp` 64 MB, so there only a `logs.db` up to about 50 MB is
  rebuilt.
- **Once.** It is recorded when both are done. A failure does not stop the start;
  the next start tries again. The rebuild begins at most three times, each
  counted before it begins, so that one the app was killed in counts too. After
  that the file is left as it is: what may be in it then are bytes of removed
  lines, in a file only the trader's account can read. A kill in the middle loses
  no row, as the new pages take effect together.
- **Said.** How many went, never what they held.
- **Not reached.** What an older version wrote to standard output is in the
  system's own log on a server (`journalctl`, `docker logs`), which OpenAlgo
  cannot clean.
- Tests: on a `logs.db` in the shape each of 1.0.4 to 1.0.16 left
  (`ai_client_lines/tests.rs`; the two shapes are read from the tags' sources).

## Not covered by a backup

Anything an upgrade changes outside the data folder (the OS keychain). Such
a change must happen only after the open has succeeded. KEY-01's keychain
migration must delete keychain entries only then.
