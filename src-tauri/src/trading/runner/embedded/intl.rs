//! The one piece of `Intl` the engine uses, which QuickJS does not have.
//!
//! `openalgo-script` reads the civil time of an instant in a zone through
//! `new Intl.DateTimeFormat('en-US', {timeZone, hourCycle: 'h23', era, year,
//! month, day, hour, minute, second}).formatToParts(date)` (its
//! `stdlib/calendar/zone.js`). Every live run needs it: the instrument facts
//! carry `timezone: "Asia/Kolkata"`, and without it the engine would treat
//! the zone as unknown (OS6005), which the chart never does.
//!
//! The shim answers that one shape from `chrono-tz`: the parts a browser
//! gives for `en-US` (month, day, year, era, hour, minute, second, with the
//! same literals), and a `RangeError` for a zone it does not hold. Other
//! options are ignored. A zone name matches without regard to case, as in
//! a browser. `chrono-tz` and a browser's ICU carry their own copies of the
//! time-zone database; the tests compare the parts with Node's.

use chrono::{Datelike, TimeZone, Timelike};
use chrono_tz::Tz;
use rquickjs::{Ctx, Function, Object};

/// The largest instant a JavaScript `Date` holds, in milliseconds.
const MAX_INSTANT_MS: f64 = 8.64e15;

/// Built in JavaScript over two host functions, then the host functions are
/// removed from the global object. A host function's `None` reaches the
/// script as `undefined`.
const SHIM: &str = r#"
(() => {
  const host = globalThis.__openalgoZones;
  delete globalThis.__openalgoZones;
  const two = (n) => (n < 10 ? '0' : '') + n;
  class DateTimeFormat {
    #zone;
    constructor(_locale, options) {
      const asked = options === undefined || options.timeZone === undefined ? 'UTC' : String(options.timeZone);
      const zone = host.name(asked);
      if (zone == null) throw new RangeError(`Invalid time zone specified: ${asked}`);
      this.#zone = zone;
    }
    formatToParts(date) {
      const instant = date === undefined ? Date.now() : Number(date);
      const f = Number.isFinite(instant) ? host.fields(this.#zone, instant) : null;
      if (f == null) throw new RangeError('Invalid time value');
      const [year, month, day, hour, minute, second] = f;
      const bc = year <= 0;
      return [
        { type: 'month', value: two(month) },
        { type: 'literal', value: '/' },
        { type: 'day', value: two(day) },
        { type: 'literal', value: '/' },
        { type: 'year', value: String(bc ? 1 - year : year) },
        { type: 'literal', value: ' ' },
        { type: 'era', value: bc ? 'BC' : 'AD' },
        { type: 'literal', value: ', ' },
        { type: 'hour', value: two(hour) },
        { type: 'literal', value: ':' },
        { type: 'minute', value: two(minute) },
        { type: 'literal', value: ':' },
        { type: 'second', value: two(second) },
      ];
    }
    format(date) {
      return this.formatToParts(date).map((p) => p.value).join('');
    }
    resolvedOptions() {
      return { locale: 'en-US', calendar: 'gregory', numberingSystem: 'latn', timeZone: this.#zone, hourCycle: 'h23' };
    }
  }
  Object.defineProperty(globalThis, 'Intl', {
    value: Object.freeze({ DateTimeFormat }),
    writable: false,
    enumerable: false,
    configurable: false,
  });
})();
"#;

/// Install `Intl.DateTimeFormat` in this context.
pub(super) fn install(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let host = Object::new(ctx.clone())?;
    host.set(
        "name",
        Function::new(ctx.clone(), |asked: String| {
            zone_named(&asked).map(|z| z.name().to_string())
        })?,
    )?;
    host.set(
        "fields",
        Function::new(ctx.clone(), |zone: String, instant: f64| {
            zone_named(&zone).and_then(|z| civil_fields(z, instant))
        })?,
    )?;
    ctx.globals().set("__openalgoZones", host)?;
    ctx.eval::<(), _>(SHIM)
}

/// A zone by its name, exactly or else ignoring case.
fn zone_named(name: &str) -> Option<Tz> {
    name.parse::<Tz>().ok().or_else(|| {
        chrono_tz::TZ_VARIANTS
            .iter()
            .find(|z| z.name().eq_ignore_ascii_case(name))
            .copied()
    })
}

/// Year (proleptic, 0 is 1 BC), month, day, hour, minute and second of an
/// instant (UTC milliseconds) on the zone's clock.
fn civil_fields(zone: Tz, instant: f64) -> Option<Vec<i64>> {
    if !instant.is_finite() || instant.abs() > MAX_INSTANT_MS {
        return None;
    }
    let at = zone
        .timestamp_millis_opt(instant.floor() as i64)
        .single()?
        .naive_local();
    Some(vec![
        i64::from(at.year()),
        i64::from(at.month()),
        i64::from(at.day()),
        i64::from(at.hour()),
        i64::from(at.minute()),
        i64::from(at.second()),
    ])
}
