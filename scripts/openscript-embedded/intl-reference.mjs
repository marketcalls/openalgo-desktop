/**
 * Desktop: what a browser's `Intl` answers for the one formatter the
 * OpenScript engine builds (`stdlib/calendar/zone.js` in openalgo-script),
 * recorded from Node's ICU for every zone it knows, at instants around
 * daylight-saving changes, long before and long after now. The server
 * build's `Intl` shim (`trading/runner/embedded/intl.rs`) is held to it by
 * `tests/it/embedded_runner/intl.rs`.
 *
 *     node scripts/openscript-embedded/intl-reference.mjs > \
 *       src-tauri/tests/fixtures/openscript_embedded/intl_parts.json
 *
 * Each value is `era|year|month|day|hour|minute|second` as formatToParts
 * gives them for `en-US`.
 */

const OPTIONS = {
  hourCycle: 'h23',
  era: 'short',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
}

function bce(year) {
  const d = new Date(0)
  d.setUTCFullYear(year, 0, 1)
  return d.getTime()
}

const INSTANTS = [
  Date.UTC(2026, 11, 18, 3, 4, 5),
  // United States, 2026: clocks forward 8 March, back 1 November.
  Date.UTC(2026, 2, 8, 6, 59, 59),
  Date.UTC(2026, 2, 8, 7, 0, 0),
  Date.UTC(2026, 10, 1, 5, 59, 59),
  Date.UTC(2026, 10, 1, 6, 0, 0),
  // Europe, 2026: forward 29 March, back 25 October.
  Date.UTC(2026, 2, 29, 0, 59, 59),
  Date.UTC(2026, 2, 29, 1, 0, 0),
  Date.UTC(2026, 9, 25, 0, 59, 59),
  Date.UTC(2026, 9, 25, 1, 0, 0),
  // Southern hemisphere, 2026: Australia back 5 April, forward 4 October.
  Date.UTC(2026, 3, 4, 15, 59, 59),
  Date.UTC(2026, 9, 3, 16, 0, 0),
  Date.UTC(2000, 0, 1, 0, 0, 0),
  0,
  -1,
  Date.UTC(2037, 6, 1, 12, 0, 0),
  bce(1),
  bce(-5),
]

function partsOf(zone, instant) {
  const f = new Intl.DateTimeFormat('en-US', { ...OPTIONS, timeZone: zone })
  const found = {}
  for (const p of f.formatToParts(new Date(instant))) found[p.type] = p.value
  return ['era', 'year', 'month', 'day', 'hour', 'minute', 'second'].map((k) => found[k]).join('|')
}

const zones = {}
for (const zone of ['UTC', ...Intl.supportedValuesOf('timeZone')]) {
  zones[zone] = INSTANTS.map((t) => partsOf(zone, t))
}

// One zone per line, so a change of database reads as a diff of zones.
const source = `node ${process.versions.node}, icu ${process.versions.icu}, tz ${process.versions.tz}`
const lines = Object.entries(zones).map(([z, v]) => `  ${JSON.stringify(z)}: ${JSON.stringify(v)}`)
process.stdout.write(
  `{\n "source": ${JSON.stringify(source)},\n "instants": ${JSON.stringify(INSTANTS)},\n "zones": {\n${lines.join(',\n')}\n }\n}\n`
)
