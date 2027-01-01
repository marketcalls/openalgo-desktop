//! What a chart is coloured against, with the figures worked by hand: two
//! sessions of five-minute bars and daily candles whose closes differ from
//! the last five-minute ones, as an exchange's closing price does.

use super::*;
use crate::agent::contract::tool::Surface;
use crate::agent::tools::testkit::Kit;
use crate::brokers::mock::MockCall;
use crate::brokers::types::Candle;
use crate::services::auth_service::AuthService;

/// 00:00 IST on 7, 8 and 9 October 2026.
const SEVENTH: i64 = 1_791_311_400;
const EIGHTH: i64 = SEVENTH + 86_400;
const NINTH: i64 = EIGHTH + 86_400;
/// 09:15 IST after midnight.
const OPEN: i64 = 33_300;

fn candle(timestamp: i64, close: f64) -> Candle {
    Candle {
        timestamp,
        open: close,
        high: close,
        low: close,
        close,
        volume: 100,
        oi: 0,
    }
}

/// INFY closed the 8th at 1,499.50; its last five-minute bar of that day
/// closed at 1,504. The 9th's daily candle is still forming.
fn kit() -> Kit {
    let kit = Kit::new();
    let five_minute = vec![
        candle(EIGHTH + OPEN, 1500.0),
        candle(EIGHTH + OPEN + 300, 1504.0),
        candle(NINTH + OPEN, 1510.0),
        candle(NINTH + OPEN + 300, 1512.0),
    ];
    let daily = vec![
        candle(SEVENTH, 1490.0),
        candle(EIGHTH, 1499.5),
        candle(NINTH, 1512.0),
    ];
    let mut answers = kit.mock.history_by_interval.lock();
    answers.insert("5m".into(), five_minute);
    answers.insert("D".into(), daily);
    drop(answers);
    kit
}

fn bars(closes: &[(i64, f64)]) -> Vec<Map<String, Value>> {
    closes
        .iter()
        .map(|(time, close)| {
            let mut bar = Map::new();
            bar.insert("time".into(), json!(time));
            bar.insert("close".into(), json!(close));
            bar
        })
        .collect()
}

fn today() -> Vec<Map<String, Value>> {
    bars(&[(NINTH + OPEN, 1510.0), (NINTH + OPEN + 300, 1512.0)])
}

async fn reference(
    kit: &Kit,
    interval: &str,
    bars: &[Map<String, Value>],
) -> (Option<Reference>, Vec<String>) {
    let ctx = kit.ctx(Surface::Chat);
    let reader = DailyReader {
        ctx: &ctx,
        symbol: "INFY",
        exchange: "NSE",
        source: "api",
        daily: "D",
    };
    let mut notices = Vec::new();
    let found = reference_close(&reader, interval, bars, &mut notices).await;
    (found, notices)
}

fn daily_reads(kit: &Kit) -> usize {
    let daily = |c: &MockCall| matches!(c, MockCall::History(r) if r.interval == "D");
    kit.mock.calls().iter().filter(|c| daily(c)).count()
}

const PREVIOUS: Reference = Reference {
    close: 1499.5,
    source: ReferenceSource::PreviousClose,
};

/// The day's return is measured from the 8th's close of 1,499.50: not from
/// its last five-minute bar (1,504), today's open (1,510) or today's forming
/// candle (1,512).
#[tokio::test]
async fn an_intraday_chart_is_measured_from_the_previous_close() {
    let kit = kit();
    assert_eq!(
        reference(&kit, "5m", &today()).await,
        (Some(PREVIOUS), vec![])
    );
    // Several sessions on the chart: still the last one's day return.
    let two_days = bars(&[
        (EIGHTH + OPEN, 1500.0),
        (NINTH + OPEN, 1510.0),
        (NINTH + OPEN + 300, 1512.0),
    ]);
    assert_eq!(
        reference(&kit, "5m", &two_days).await,
        (Some(PREVIOUS), vec![])
    );
    let asked = kit.mock.calls().into_iter().find_map(|c| match c {
        MockCall::History(r) => Some((r.start.to_string(), r.end.to_string())),
        _ => None,
    });
    assert_eq!(asked, Some(("2026-09-29".into(), "2026-10-08".into())));
}

#[tokio::test]
async fn a_daily_chart_is_measured_from_its_first_bar() {
    let kit = kit();
    let daily = bars(&[(SEVENTH, 1490.0), (EIGHTH, 1499.5)]);
    for interval in ["D", "W", "M", "1D"] {
        let (found, notices) = reference(&kit, interval, &daily).await;
        let first = Reference {
            close: 1490.0,
            source: ReferenceSource::FirstBar,
        };
        assert_eq!(found, Some(first), "{}", interval);
        assert!(notices.is_empty());
    }
    assert_eq!(daily_reads(&kit), 0);
    assert_eq!(reference(&kit, "5m", &[]).await, (None, vec![]));
}

/// A previous close that cannot be read is said, never guessed, and the next
/// chart asks again.
#[tokio::test]
async fn an_unreadable_previous_close_is_said() {
    let kit = kit();
    kit.mock.history_by_interval.lock().remove("D");
    *kit.mock.history.lock() = Some(Err("the broker is busy".into()));
    let first = Reference {
        close: 1510.0,
        source: ReferenceSource::FirstBar,
    };
    assert_eq!(
        reference(&kit, "5m", &today()).await,
        (Some(first), vec![FALLBACK_NOTICE.to_string()])
    );
    // The broker answers, but with no session before the chart's.
    *kit.mock.history.lock() = Some(Ok(vec![candle(NINTH, 1512.0)]));
    assert_eq!(reference(&kit, "5m", &today()).await.0, Some(first));
    *kit.mock.history.lock() = Some(Ok(vec![candle(EIGHTH, 1499.5)]));
    assert_eq!(reference(&kit, "5m", &today()).await.0, Some(PREVIOUS));
}

/// Several charts of one instrument cost one daily read, until a sign-out
/// or a change of broker clears what was kept.
#[tokio::test]
async fn a_previous_close_is_read_once_until_the_caches_are_cleared() {
    let kit = kit();
    for _ in 0..3 {
        assert_eq!(reference(&kit, "5m", &today()).await.0, Some(PREVIOUS));
    }
    assert_eq!(daily_reads(&kit), 1);
    AuthService::clear_caches(kit.app());
    assert_eq!(reference(&kit, "5m", &today()).await.0, Some(PREVIOUS));
    assert_eq!(daily_reads(&kit), 2);
}

/// A close read from the broker while the caches are cleared (a sign-out, a
/// switch of broker) answers its own chart and is not kept.
#[test]
fn a_close_read_across_a_clear_is_not_kept() {
    let closes = PreviousCloses::default();
    let key = || {
        let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap_or_default();
        (
            "zerodha".to_string(),
            "INFY".to_string(),
            "NSE".to_string(),
            day,
            "api".to_string(),
        )
    };
    let now = Instant::now();
    let (_, read_at) = closes.0.get_with_generation(&key(), now);
    closes.clear();
    closes.0.fill(key(), 1499.5, read_at, now);
    assert_eq!(closes.0.get_with_generation(&key(), now).0, None);
    let (_, read_at) = closes.0.get_with_generation(&key(), now);
    closes.0.fill(key(), 1499.5, read_at, now);
    assert_eq!(closes.0.get_with_generation(&key(), now).0, Some(1499.5));
}
