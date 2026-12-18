//! The `Intl.DateTimeFormat` the embedded runtime supplies (QuickJS has
//! none), against what Node's ICU answered for the same formatter
//! (`tests/fixtures/openscript_embedded/intl_parts.json`, recorded by
//! `scripts/openscript-embedded/intl-reference.mjs`), and the JavaScript the
//! engine relies on.

use super::{runtime, TEST_BUDGET};
use serde_json::Value;

/// One call answering every instant's parts for a zone, as the fixture
/// writes them.
const PARTS: &str = r#"
globalThis.partsIn = (zone, instants) => JSON.stringify(JSON.parse(instants).map((t) => {
  const f = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', era: 'short',
    year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit',
    second: '2-digit' });
  const found = {};
  for (const p of f.formatToParts(new Date(t))) found[p.type] = p.value;
  return ['era', 'year', 'month', 'day', 'hour', 'minute', 'second'].map((k) => found[k]).join('|');
}));
"#;

/// Zones whose history `chrono-tz`'s copy of the time-zone database tells
/// differently from Node's at the fixture's instants, each with its reason.
/// Node's is 2026a; `chrono-tz` 0.10.4 carries 2025b.
const DIFFERENT_DATABASE: &[&str] = &[
    // 2026a moved Moldova's 2026 clock changes from 02:00 and 03:00 local
    // time to the EU's 01:00 UTC; an hour apart on the two change days.
    "Europe/Chisinau",
];

#[test]
fn the_intl_shim_answers_as_node_does_for_every_zone() {
    let fixture: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/openscript_embedded/intl_parts.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let instants = fixture["instants"].to_string();
    let rt = runtime();
    rt.evaluate(PARTS, TEST_BUDGET).unwrap();
    let mut differ = Vec::new();
    let zones = fixture["zones"].as_object().unwrap();
    assert!(zones.len() > 400, "the fixture holds every zone Node knows");
    for (zone, expected) in zones {
        let got = rt.call_text("partsIn", &[zone, &instants], TEST_BUDGET);
        let got: Value = match got {
            Ok(text) => serde_json::from_str(&text).unwrap(),
            Err(e) => {
                differ.push(format!("{}: {:?}", zone, e));
                continue;
            }
        };
        if &got != expected && !DIFFERENT_DATABASE.contains(&zone.as_str()) {
            differ.push(format!("{}: got {} expected {}", zone, got, expected));
        }
    }
    assert!(
        differ.is_empty(),
        "{} zones differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// The zone's name is found whatever its case, and a name no database
/// holds is the browser's `RangeError`. (The engine reads only the parts:
/// `resolvedOptions` answers the database's name, where Node's ICU answers
/// its own older one, `Asia/Calcutta`.)
#[test]
fn a_zone_is_found_whatever_its_case_and_an_unknown_one_is_a_range_error() {
    let rt = runtime();
    let answer = rt
        .call_text(
            "eval",
            &[r#"
            const f = (zone) => {
              try {
                return new Intl.DateTimeFormat('en-US', { timeZone: zone }).resolvedOptions().timeZone;
              } catch (e) {
                return `${e.name}: ${e.message}`;
              }
            };
            [f('asia/kolkata'), f('Asia/Kolkata'), f('UTC'), f('utc'), f('Mars/Base')].join(', ')
            "#],
            TEST_BUDGET,
        )
        .unwrap();
    assert_eq!(
        answer,
        "Asia/Kolkata, Asia/Kolkata, UTC, UTC, RangeError: Invalid time zone specified: Mars/Base"
    );
}

/// The rows of the plan's table the engine needs from the language itself
/// (docs/server-build.md, W4): present in QuickJS-NG, checked here so a
/// change of interpreter cannot drop one unnoticed.
#[test]
fn the_runtime_has_the_javascript_the_engine_uses() {
    let rt = runtime();
    let answer = rt
        .call_text(
            "eval",
            &[r#"
            [
              typeof BigInt === 'function' && (2n ** 64n).toString() === '18446744073709551616',
              /\p{L}+/u.test('Kolkata'),
              [1, 2, 3].at(-1) === 3,
              Object.hasOwn({ a: 1 }, 'a'),
              'a-b-c'.replaceAll('-', '+') === 'a+b+c',
              typeof Promise === 'function' && typeof Date.now() === 'number',
              typeof setTimeout === 'undefined',
              Math.sqrt(2) === 1.4142135623730951,
            ].join(',')
            "#],
            TEST_BUDGET,
        )
        .unwrap();
    // setTimeout comes from a run's event loop, not from the runtime.
    assert_eq!(answer, "true,true,true,true,true,true,true,true");
}
