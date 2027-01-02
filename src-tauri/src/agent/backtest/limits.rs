//! How many bars one backtest may walk, so that one that could not end in time
//! is refused before it starts, with what would fit.

use super::order::{warm_up_days, Order};
use std::time::Duration;

/// How long one backtest may take, its bars read included (the web's 90 s).
pub const TIME: Duration = Duration::from_secs(90);
/// Series a strategy may read beside its own.
pub const OTHER_SERIES: usize = 5;
/// The largest answer a run may give.
pub const ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// Bars of one series a run may walk where a script has the web view's compiler,
/// which makes machine code of it: 100,000 bars of the test strategy took 21.4 s
/// in Node 22 on an M1 (1 January 2027).
pub const IN_A_WINDOW: usize = 100_000;

/// Bars of one series a run may walk in the server's own engine, which only
/// interprets a script. Held low until that engine itself is measured: without
/// its compiler Node 22 took 20.9 s for 20,000 bars on an M1 (1 January 2027).
pub const IN_PROCESS: usize = 10_000;

/// Trading days in a year, fewer than any exchange here had since 2015: an
/// estimate that is too low refuses nothing that would have fitted.
const SESSIONS_A_YEAR: i64 = 240;
/// Minutes of the shortest session, for the same reason.
const SESSION_MINUTES: i64 = 375;

/// Bars of one series a run may walk in this build.
pub fn most_bars() -> usize {
    if cfg!(feature = "runner-window") {
        IN_A_WINDOW
    } else {
        IN_PROCESS
    }
}

/// The minutes of an interval shorter than a day.
pub fn minutes(interval: &str) -> Option<i64> {
    let (number, each) = match interval.strip_suffix('m') {
        Some(number) => (number, 1),
        None => (interval.strip_suffix('h')?, 60),
    };
    number
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(|n| n * each)
}

/// At least how many bars `days` calendar days have.
fn about(interval: &str, days: i64) -> i64 {
    let a_session = minutes(interval).map_or(1, |each| (SESSION_MINUTES / each).max(1));
    days * SESSIONS_A_YEAR / 365 * a_session
}

/// Why an order has more bars than one run walks, before any is read.
pub fn too_long(order: &Order) -> Option<String> {
    let days = order.days() + warm_up_days(&order.interval);
    let bars = usize::try_from(about(&order.interval, days)).unwrap_or(0);
    (bars > most_bars()).then(|| does_not_fit(bars, &order.interval))
}

/// What is said of an order with `bars` bars, and what would fit.
pub fn does_not_fit(bars: usize, interval: &str) -> String {
    let most = most_bars();
    format!(
        "That is about {} bars of {} with the ones before the start that ready the indicators, and one backtest runs at most {} here, so that it ends within {} seconds. {}",
        grouped(bars),
        interval,
        grouped(most),
        TIME.as_secs(),
        what_fits(interval, most)
    )
}

fn what_fits(interval: &str, most: usize) -> String {
    let day = about(interval, 365).max(1);
    let days = i64::try_from(most).unwrap_or(i64::MAX) * 365 / day - warm_up_days(interval);
    let period = match days {
        d if d >= 730 => format!("at most {} years", d / 365),
        d if d >= 60 => format!("at most {} months", d / 30),
        d => format!("at most {} days", d.max(1)),
    };
    format!("Use a longer interval, or a period of {}.", period)
}

fn grouped(bars: usize) -> String {
    super::card::in_groups(bars.to_string())
}
