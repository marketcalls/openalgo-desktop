# Historify

The trader's own store of price history: the page at `/historify` downloads
candles from the connected broker into a database on the computer, keeps them
up to date on a schedule, and gives them back as charts, files and API
answers. It is for the trader who studies past prices, backtests, or wants
history that stays when a broker session ends.

## Scope

In scope, in the desktop app and the server build alike:

- the Historify watchlist, download jobs and schedules
- the candles stored, the timeframes built from them, their catalog
- imports, exports and the charts at `/historify/charts`
- how the store behaves when OpenAlgo is closed or killed

Out of scope: history read straight from the broker and the history endpoint
([market-data.md](market-data.md)), the charting terminal
([charting-terminal.md](charting-terminal.md)), and Sector Rotation, which
reads this store ([options-and-analysis-tools.md](options-and-analysis-tools.md)).

## Requirements

### Watchlist

- **FR-HIS-01** A symbol is stored under its name in the master contract: `M_M` becomes `M&M`, and the answer names every symbol that was renamed. (`src-tauri/src/historify/symbol_resolution.rs`)
- **FR-HIS-02** Bulk Add stores the symbols it knows and names each refused one with its reason; the refused ones stay in the box to be corrected. (`src/pages/Historify.tsx`)
- **FR-HIS-03** A symbol that is not in the master contract, or could be two different ones, is refused and not guessed. (`src-tauri/src/historify/symbol_resolution.rs`)

### Downloads

- **FR-HIS-04** Only 1 minute and daily candles are downloaded; every other timeframe is built from them. (`src-tauri/src/historify/interval.rs`)
- **FR-HIS-05** A download without a connected broker is refused and says to sign in to the broker. (`src-tauri/src/historify/source.rs`)
- **FR-HIS-06** A job shows its progress symbol by symbol and ends as completed, or completed with errors when a symbol failed. (`src-tauri/src/historify/jobs/processor.rs`)
- **FR-HIS-07** Retry downloads only the symbols that failed, and two retries at once start one. (`src-tauri/src/historify/jobs/mod.rs`)
- **FR-HIS-08** Pause lets the symbol in progress finish and starts no other until the trader resumes. (`src-tauri/src/historify/jobs/processor.rs`)
- **FR-HIS-09** Cancel ends a waiting, running or paused job; the symbol it interrupted is not marked as downloaded. (`src-tauri/src/historify/jobs/mod.rs`)
- **FR-HIS-10** At most 5 jobs download at the same time, the others wait, and history requests of all jobs together start at least 350 ms apart. (`src-tauri/src/historify/jobs/mod.rs`)
- **FR-HIS-11** An incremental download asks the broker only for the days before the first and after the last stored candle, and skips a symbol whose range is already covered. When the broker's plan does not hold the days before, the days after are downloaded all the same, and the job says which days are missing. (`src-tauri/src/historify/jobs/processor.rs`)
- **FR-HIS-12** Candles downloaded twice are stored once, and the newer value stands. (`src-tauri/src/historify/db/mod.rs`)

### Schedules

- **FR-HIS-13** A schedule downloads the Historify watchlist every day at a time in IST, or every so many minutes or hours, and always incrementally. (`src-tauri/src/historify/scheduler.rs`)
- **FR-HIS-14** A run missed by up to 5 minutes, because OpenAlgo was closed or busy, runs once; a later one is skipped and the next run is worked out from now. (`src-tauri/src/historify/scheduler.rs`)
- **FR-HIS-15** A schedule never runs twice at the same time. (`src-tauri/src/historify/scheduler.rs`)
- **FR-HIS-16** A run with an empty watchlist or no broker downloads nothing and records which of the two it was. (`src-tauri/src/historify/scheduler.rs`)
- **FR-HIS-17** A paused or disabled schedule does not run, and its next run is worked out afresh when it is resumed or enabled. (`src-tauri/src/historify/scheduler.rs`)
- **FR-HIS-18** Due schedules start on time also while a large import or delete holds the store. (`src-tauri/src/historify/scheduler.rs`)

### Timeframes and charts

- **FR-HIS-19** Intraday timeframes start at the session's open, 09:15 IST or 09:00 for MCX, CDS and BCD, and start again each day. (`src-tauri/src/historify/db/mod.rs`)
- **FR-HIS-20** Weeks, months, quarters and years are built from stored daily candles on the Indian calendar, and a candle of several months does not break at the new year. (`src-tauri/src/historify/db/mod.rs`)
- **FR-HIS-21** A chart offers only the timeframes the stored data can give, and says which download is missing for the others. (`src/lib/historify/intervals.ts`)
- **FR-HIS-22** Historify charts show stored candles only and never turn live. (`src/lib/chart/feeds/historifyFeed.ts`)
- **FR-HIS-23** `/api/v1/history` with `source` set to `db` reads this store, and a symbol that is not stored answers with a hint to download it. (`src-tauri/src/historify/service.rs`)

### Import and export

- **FR-HIS-24** Data is exported as CSV, tab-separated text, Parquet or a ZIP of one CSV per symbol and timeframe, with dates and times in IST. (`src-tauri/src/historify/export.rs`)
- **FR-HIS-25** A CSV or Parquet export imports again without a change. (`src-tauri/src/historify/import.rs`)
- **FR-HIS-26** An export can be downloaded once, and files left waiting are removed when OpenAlgo closes. (`src-tauri/src/historify/export.rs`)
- **FR-HIS-27** An import names the columns that are missing, leaves out rows that cannot be read, and reads a time without a zone as IST. (`src-tauri/src/historify/import.rs`)

### Storage and crash safety

- **FR-HIS-28** Everything is stored in `historify.duckdb` in OpenAlgo's data folder, and a change is saved whole or not at all. (`src-tauri/src/db/duckdb/mod.rs`)
- **FR-HIS-29** Closing OpenAlgo stops the downloads cleanly, and an interrupted job comes back paused, to be resumed without downloading saved symbols again. (`src-tauri/src/historify/jobs/processor.rs`)
- **FR-HIS-30** After a crash the store opens again with everything saved before; changes that cannot be recovered are set aside in a file, never deleted. (`src-tauri/src/db/duckdb/recovery.rs`)
- **FR-HIS-31** When changes could not be recovered, the Health page says so in plain words and tells the trader what to check. (`src-tauri/src/state.rs`)
- **FR-HIS-32** A damaged database file does not stop OpenAlgo from opening: the file is set aside in the data folder, never deleted, Historify starts empty, and the Health page names the file and says what to do. When no empty file can be made either, the damaged one goes back, so the next start says it again. A file that cannot be opened for another reason (in use, no permission, a full disk) stays where it is and OpenAlgo says why it did not open. (`src-tauri/src/db/duckdb/recovery.rs`)
- **FR-HIS-33** A store written by an earlier version of the app or by OpenAlgo web opens with its rows. (`src-tauri/src/db/duckdb/migrations.rs`)
- **FR-HIS-34** Historify answers only the signed-in trader, and a change needs the page's own token. (`src-tauri/src/server/routes/historify/mod.rs`)

## Limits and defaults

| Item | Value | Read from |
| --- | --- | --- |
| Timeframes downloaded | 1m and D | `src-tauri/src/historify/interval.rs` |
| Jobs downloading at once | 5 | `src-tauri/src/historify/jobs/mod.rs` |
| Wait between symbols | 1 to 3 seconds; 5 to 10 seconds after every 10 symbols | `src-tauri/src/historify/jobs/mod.rs` |
| Between two history requests | 350 ms, all jobs together | `src-tauri/src/historify/jobs/mod.rs` |
| Late run of a schedule still made | up to 5 minutes late | `src-tauri/src/historify/scheduler.rs` |
| Days a schedule looks back | 1 to 365 | `src-tauri/src/server/routes/historify/schedules.rs` |
| Largest file to import | 100 MB | `src-tauri/src/server/routes/historify/mod.rs` |
| Exports waiting for download | 8 | `src-tauri/src/historify/export.rs` |
| Exchanges | 13, from NSE to CRYPTO | `src-tauri/src/historify/mod.rs` |
| Schedules run | only while OpenAlgo is open and a broker is connected | `src-tauri/src/historify/scheduler.rs` |

## Different from OpenAlgo web

- A write that fails is an error. The web counted it as a failed symbol named
  "batch" inside a successful answer.
- A store that a crash left unreadable is opened again from its last saved
  state, with an alert on the Health page. One damaged record would otherwise
  have kept Historify from opening at all.

## Related

- Feature file: [historify.feature](../bdd/historify.feature)
- User guide: [Tools](../userguide/31-tools/README.md) (Sector Rotation reads
  this store),
  [Troubleshooting](../user/troubleshooting.md#historify-says-some-changes-could-not-be-recovered)
- API: [History](../api/market-data/history.md)
- Related requirements: [market-data.md](market-data.md),
  [charting-terminal.md](charting-terminal.md),
  [options-and-analysis-tools.md](options-and-analysis-tools.md)
