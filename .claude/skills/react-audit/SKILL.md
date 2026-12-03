---
name: react-audit
description: Run React Doctor on OpenAlgo Desktop frontend changes and fix what it finds. Use after any change under src/ (components, hooks, pages, lib, the desktop-only code), before committing frontend work, when carrying a web frontend commit over, when the frontend-react-doctor CI job fails, when asked to "run react doctor" or clean up React findings, and when bumping the pinned React Doctor version. Covers the pinned install, which findings block, how to fix the patterns this codebase hits, and how to mark a false positive.
---

# React audit (React Doctor)

React Doctor catches React code that compiles and passes its tests but
misbehaves at runtime: a ref written during render, an effect that leaves a
socket or timer behind, a failed reply read as a success, a list keyed so that
rows swap their state. `npx tsc -b`, Biome and Vitest do not see these.

This is the web's `react-audit` skill (OpenAlgo web `d65432608`) adapted to
the desktop: the frontend is the repo root, so every path is `src/...` (the
web's `frontend/src/...`) and every command runs from the repo root.

The `frontend-react-doctor` CI job fails on **any error and any warning in the
Bugs or Security categories**. Performance, Accessibility and Maintainability
findings are advisory (`doctor.config.json` at the repo root). The job is in
`ci-ok`'s `needs`, so a new Bugs or Security finding blocks the merge. From
1.0.11 the gate holds the whole of `src/`, desktop-only code included, at zero
errors and zero Bugs and Security findings, so any new one is yours.

## The pinned tool

React Doctor and its whole dependency tree are pinned in their own lockfile,
`tools/react-doctor/package.json` and `tools/react-doctor/package-lock.json`,
apart from the app's `package.json`: the app's `npm ci` never installs it (or
its TypeScript 5 beside the app's TypeScript 7), `npm audit --omit=dev` stays
about the app, and the tool's tree is hashed and scanned by Trivy like any
other lockfile. `npx react-doctor@<version>` would pin only the CLI and fetch
its 19 dependencies fresh on every run, outside any lockfile or cooldown.

Install it once per checkout or worktree (a worktree has no `node_modules`):

```bash
npm ci --ignore-scripts --no-audit --no-fund                          # the app, if not done yet
npm ci --prefix tools/react-doctor --ignore-scripts --no-audit --no-fund
```

The `doctor` script in the root `package.json` runs the package's own `bin`
through `node` (so it works where `.bin` holds Windows `.cmd` shims) with
`--yes --no-score --no-supply-chain --no-telemetry`: no score upload, no
Socket.dev dependency lookup, no crash reports or usage data. The scan runs
entirely on the machine. Always go through the script, never
`npx react-doctor@latest`.

## Commands

```bash
npm run doctor -- --blocking warning --verbose src/pages/Foo.tsx src/hooks/useBar.ts  # the files you changed
npm run doctor -- --blocking warning --verbose                                        # exactly what CI runs
npm run doctor -- --json --json-out "$SCRATCH/rd.json"                                 # for a script
```

`--blocking warning` with `doctor.config.json` exits 1 on an error or a Bugs
or Security warning and 0 when only advisory findings are left, for a list of
files as for the whole project. Without it only errors fail.

Scan the files you changed. A full scan is for a cleanup, a version bump, or
the integration of several branches. Keep JSON reports and logs out of the
repo (the scratchpad, or the lane's logs folder).

The machine is shared: the scan lints across every core by default. While
other agents build, set `REACT_DOCTOR_PARALLEL=2` (or `--no-parallel`).

## Each finding ends one of two ways

- **Fixed**: the failure is real; fix the root cause with the smallest change
  that keeps behaviour, interfaces and the trader-facing text.
- **Rejected**: the rule's failure condition provably does not hold. Put a
  suppression directly above the line React Doctor reports (read the line from
  the scan: for `exhaustive-deps` it is often the dependency array, not the
  hook):

  ```ts
  // react-doctor-disable-next-line react-doctor/no-fetch-in-effect -- runs once on mount with no dependencies, so no stale reply can land
  ```

  In JSX: `{/* react-doctor-disable-next-line react-doctor/<rule> -- <reason> */}`.
  The reason names the code that makes it safe. "False positive" alone is not a
  reason. Never suppress a real failure, and never turn a rule off in
  `doctor.config.json`.

**A Biome ignore and a React Doctor suppression on the same line of code**
cannot be stacked: Biome stops honouring its ignore once another comment sits
between it and the hook. Put both on one line; both tools read it:

```ts
// biome-ignore lint/correctness/useExhaustiveDependencies: <why> // react-doctor-disable-next-line react-doctor/exhaustive-deps -- <why>
```

**A suppression carried from the web stays verbatim**, reason included, so
later web diffs to the same lines keep applying (the `web-sync` skill). Where
the desktop departs from the web at that line, write the desktop's own reason
next to the departure.

**Generated files are never suppressed by hand.** `src/lib/trading/chromeIcons.ts`
and `src/lib/trading/drawingToolMetadata.ts` come from the generators in
`scripts/` (CLAUDE.md, "Bumping openalgo-charts is one change"); an inline
comment fails their `--check`. `doctor.config.json` leaves them out of the
scan instead.

**One finding can stand in for another.** `no-derived-state` (on a `setState`
inside an effect) and `no-derived-state-effect` (on the effect itself) report
the same pattern once: suppress the first and the second appears on the
effect's line (`useExpiryLookup`). After adding a suppression, scan the file
again; `--no-respect-inline-disables` shows what every suppression in it hides.

## The patterns this codebase uses

They apply to the web's pages and to the desktop's own code alike
(`src/components/desktop/**`, `src/lib/desktop*.ts`, `src/runner/**`, the hooks
and API modules the desktop added).

**A ref that holds the latest prop or state** for a callback that outlives a
render (a chart, a socket, a window listener): never `ref.current = value` in
the component body. React can render and throw the result away, and the write
leaks a value that never reached the screen. Write it in an insertion effect,
which runs after the commit and before every other effect:

```ts
const onPickRef = useRef(onPick)
useInsertionEffect(() => {
  onPickRef.current = onPick
})
```

Do not wrap this in a custom hook: React Doctor cannot tell that a ref returned
by one is stable, and asks for it in every dependency array. Lazy initialisation
(`if (ref.current === null) ref.current = create()`) is allowed as it is.

A value the render itself needs must not be read back from such a ref: it is
one commit late there. Compute it from the value (`/scalping` derives its
predefined SL and target warning from `predefConfig`, not `predefRef.current`).

**A reply from OpenAlgo's own API**: read it with `readJsonReply(response)` from
`@/lib/jsonReply`, not `response.json()`. The server explains a failure in the
body (`{ status: 'error', message }`) and pages show that message; the helper
keeps it and marks any failed HTTP status `status: 'error'`, so a page waiting
for `status === 'success'` takes its failure path. Code that uses fields
without checking `status` must check it. Get the CSRF token from
`fetchCSRFToken` in `@/api/client` (it throws on a failed reply); do not copy it
into a page or hook.

**A connection opened after an await** (a WebSocket after fetching its URL):
check a mounted ref after the awaits, and store the handle the moment it exists,
so the unmount cleanup can always close it:

```ts
if (!mountedRef.current) return
socketRef.current = new WebSocket(url)
const socket = socketRef.current
```

A close handler that reconnects checks the mounted ref too, or it reconnects a
page that has gone. Where a connect can also be abandoned by the trader (a
Disconnect while the address is on its way), the desktop gives each attempt an
epoch and folds the mounted ref into one check (`useWebSocketTester`, PG-01:
`current()` is `mountedRef.current && attempt === attemptRef.current`).

**A timer started by an event**, not by the effect: it must not fire after the
component has gone. Either keep the handles in a Set the unmount cleanup clears
(the web's `useOrderEventRefresh`), or, as the desktop's `useOrderEventRefresh`
does, keep one coalescing timer per subscription inside the effect and clear it
in that effect's cleanup.

**An effect that fetches and has dependencies that change**: a stale reply can
land after a newer one. Guard it with a `cancelled` flag the cleanup sets, an
AbortController, or the page's request generation (`useRequestGeneration`, the
option tool pages). New server state belongs in TanStack Query (`useQuery`). A
mount-only fetch (`[]`) has no race and may be suppressed with that reason.

**State that follows a prop** (a dialog that resets its form when opened):
derive it during render when you can. Otherwise use React's guarded render
update, not an effect, which paints the previous form for a frame:

```ts
const [seenFor, setSeenFor] = useState(open)
if (!Object.is(open, seenFor)) {
  setSeenFor(open)
  if (open) resetForm()
}
```

Compare with `Object.is`, as effect dependencies are, so a NaN does not count as
a change. Every value compared must keep its identity between renders (a
primitive, a memo, state, a `useCallback`): an object built inline is new every
render, the condition never settles, and React stops with "Too many
re-renders".

**List keys**: key a row by its own id, without the index. When an id can
repeat (a partial fill reports its order id again), use `keyedRows` or
`rowKeyMap` from `@/lib/rowKeys`, which number only the repeats. A row that
holds input state and can be removed needs a stable id of its own: an index key
moves the typed value onto the next row. Where position is the identity
(market depth levels: best bid, then the next), keep the index and suppress
with that reason, because keying by price remounts every row on each tick.

**A callback used only inside an effect's handlers** (`onClose` from an Escape
listener): `useEffectEvent` (React 19.2), so the listener does not re-attach
when the parent passes a new function.

## Before you call it done

1. `npm run doctor -- --blocking warning --verbose <your files>` exits 0: no
   error and no Bugs or Security finding.
2. `npx biome ci ./src`, `npx tsc -b` and `npx tsc -p tsconfig.test.json --noEmit`:
   nothing new.
3. The tests next to or importing what you changed (`npx vitest run <files>`).
   A `fetch` mock without `ok` is not a real `Response`: add `ok: true` and a
   `status` rather than weakening the code.
4. A render-time state update you added has been seen settling: a test that
   renders it, or the page in a browser (`dev_server`, never the real data
   folder).
5. `python3 scripts/ci/code_health.py`: a fix never takes a desktop frontend
   file past 1,000 lines. Put the new code in a helper or component instead.

On a Windows checkout with `core.autocrlf` the files are CRLF, and Biome reports
every line of one as misformatted. To format, pipe the file with LF line
endings through `npx biome check --write --linter-enabled=false
--stdin-file-path=<path>` and write the result back with CRLF.

## Bumping React Doctor

A new version adds and changes rules, so the bump is one deliberate change, as
for openalgo-charts. There is no Dependabot entry for `tools/react-doctor`:
GitHub's security updates still cover its lockfile, and the Trivy scan in
`security.yml` reads it daily and whenever it changes. An advisory in the tool's
tree is fixed the way the app's are: the patched version through `overrides` in
`tools/react-doctor/package.json` (cross-spawn `^7.1.2` for GHSA-ghv9-86vm-4v8m,
2026-12-03), never an ignore, since anyone may run the tool on Windows. A
security fix is exempt from the cooldown below. Drop an override once the
pinned React Doctor's own tree has moved past it.

1. Read the release notes from the pinned version to the new one: changed
   suppression syntax, config keys (`doctor.config.json`), flags (the `doctor`
   script's `--no-score --no-supply-chain --no-telemetry`) and telemetry.
2. Set the exact version in `tools/react-doctor/package.json` and resolve the
   tree with nothing newer than the 7-day cooldown, from the repo root. Use
   npm 11, as for the app's lock: npm 10 drops the lock's `libc` fields.

   ```bash
   cd tools/react-doctor
   npx -y npm@11.21.3 install --package-lock-only --ignore-scripts --no-audit --no-fund \
     --before="$(date -u -v-7d +%Y-%m-%d)"          # GNU date: -d '7 days ago'
   cd ../..
   npm ci --prefix tools/react-doctor --ignore-scripts
   node tools/react-doctor/node_modules/react-doctor/bin/react-doctor.js --help   # the three flags still exist
   ```

   The lock diff names only that tree; nothing in the root `package-lock.json`
   moves. `npm audit --package-lock-only` in `tools/react-doctor` finds nothing.
   A `--before` date earlier than an override's version cannot resolve; wait
   for it, or resolve without `--before` and check each newer package by hand.
3. `npm run doctor -- --blocking warning --verbose` on the whole project.
4. Fix or reject every new error and Bugs or Security finding in the same pull
   request, and update this skill where a rule's advice changed.
