//! Short script jobs (`trading::script_jobs`) with a host that opens nothing:
//! the page is played here, over its own routes. Its secret and nothing else
//! opens them; it reads its bars, answers once, and however a job ends its page
//! is closed and its place given back. The engine itself is in
//! `trading_runner/embedded_jobs.rs`.

use crate::broker_support;
use crate::webui_support::{counted_body, ist, H};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use chrono::NaiveDate;
use openalgo_desktop_lib::brokers::types::Candle;
use openalgo_desktop_lib::historify::db;
use openalgo_desktop_lib::server::routes::openscript_runner::InProcessRunnerCall;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::trading::runner::host::{fragment_of, RecordingHost, RunnerHost};
use openalgo_desktop_lib::trading::script_jobs::{
    Asked, Bars, Bounds, JobKind, Places, Series, Span, Stop, BROKER, HISTORIFY,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const SECOND: Duration = Duration::from_secs(1);

/// 1 January 2024 in India, in epoch seconds.
const FIRST_DAY: i64 = 1_704_047_400;

/// A job of either kind, with bounds of the test's own.
pub(crate) struct Probe {
    pub places: Places,
    pub bounds: Bounds,
    pub job: Value,
    pub interval: String,
    /// What it was asked for, and where the bars came from.
    pub seen: Mutex<Vec<(Asked, &'static str)>>,
}

impl Probe {
    pub(crate) fn new(places: Places) -> Self {
        Self {
            places,
            bounds: Bounds {
                time: 60 * SECOND,
                bars: 1_000,
                other_series: 2,
                answer_bytes: 1_000,
                wait: Duration::ZERO,
            },
            job: json!({"script": "version 1"}),
            interval: "D".into(),
            seen: Mutex::new(Vec::new()),
        }
    }
}

impl JobKind for Probe {
    fn places(&self) -> Places {
        self.places
    }
    fn bounds(&self) -> Bounds {
        self.bounds
    }
    fn series(&self) -> Series {
        Series {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            interval: self.interval.clone(),
        }
    }
    fn job(&self) -> Value {
        self.job.clone()
    }
    fn span(&self, asked: &Asked) -> Result<Span, String> {
        // Ten days, and the warm-up begins five days earlier; of minutes all
        // there are.
        let day = |y, d| NaiveDate::from_ymd_opt(y, 1, d).unwrap();
        Ok(Span {
            from: if asked.warm || self.interval != "D" {
                day(2024, 1)
            } else {
                day(2024, 6)
            },
            to: if self.interval == "D" {
                day(2024, 15)
            } else {
                day(2026, 1)
            },
        })
    }
    fn take(&self, asked: &Asked, bars: Bars) -> Result<Vec<Value>, String> {
        self.seen.lock().push((asked.clone(), bars.source));
        Ok(bars.rows)
    }
}

/// Daily bars of `symbol` from 1 January 2024, kept by Historify.
pub(crate) fn store_days(h: &H, symbol: &str, n: i64) {
    let bars = days(n);
    let now = h.ctx.now().naive_utc();
    h.ctx
        .historify
        .db
        .mutate(|c| db::upsert_bars(c, symbol, "NSE", "D", &bars, now))
        .unwrap();
}

fn days(n: i64) -> Vec<Candle> {
    (0..n)
        .map(|i| Candle {
            timestamp: FIRST_DAY + i * 86_400,
            open: 100.0 + i as f64,
            high: 102.0 + i as f64,
            low: 99.0 + i as f64,
            close: 101.0 + i as f64,
            volume: 100,
            oi: 0,
        })
        .collect()
}

/// `n` bars of a minute of `symbol`, 375 a day from 1 January 2024, in waves.
#[cfg(feature = "embedded-runner")]
pub(crate) fn store_minutes(h: &H, symbol: &str, n: usize) {
    let price =
        |i: usize| 1_000.0 + 40.0 * (i as f64 / 37.0).sin() + 15.0 * (i as f64 / 11.0).sin();
    let bars: Vec<Candle> = (0..n)
        .map(|i| {
            let (open, close) = (price(i), price(i + 1));
            let minute = (i / 375) as i64 * 86_400 + (555 + (i % 375) as i64) * 60;
            Candle {
                timestamp: FIRST_DAY + minute,
                open,
                high: open.max(close) + 1.0,
                low: open.min(close) - 1.0,
                close,
                volume: 100,
                oi: 0,
            }
        })
        .collect();
    let now = h.ctx.now().naive_utc();
    h.ctx
        .historify
        .db
        .mutate(|c| db::upsert_bars(c, symbol, "NSE", "1m", &bars, now))
        .unwrap();
}

struct App {
    h: H,
    host: Arc<RecordingHost>,
}

/// A page's own id and secret.
#[derive(Clone)]
struct Page {
    id: String,
    token: String,
}

type Running = JoinHandle<Result<Value, Stop>>;

impl App {
    fn new() -> Self {
        let h = H::at(ist(2026, 10, 5, 10, 0));
        h.setup();
        h.session(true);
        let host = Arc::new(RecordingHost::new());
        h.ctx.trading.jobs.set_host(host.clone(), 4);
        Self { h, host }
    }

    fn start(&self, probe: Arc<Probe>, cancel: &CancellationToken) -> Running {
        let (ctx, cancel) = (self.h.ctx.clone(), cancel.clone());
        tokio::spawn(async move { ctx.trading.jobs.run(&ctx, probe, &cancel).await })
    }

    /// The page of the `n`th job opened, once it is.
    async fn page(&self, n: usize) -> Page {
        while self.host.launches().len() <= n {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let (id, token) = fragment_of(&self.host.launches()[n].page).unwrap();
        Page { id, token }
    }

    /// One request of a page, with no session of any kind.
    async fn ask(
        &self,
        page: &Page,
        method: Method,
        tail: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(format!("/openscript/job/host/{}/{}", page.id, tail))
            .header("x-runner-token", &page.token)
            .header("content-type", "application/json")
            // Without a window only calls made in this process are answered.
            .extension(InProcessRunnerCall)
            .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
            .unwrap();
        self.h.json(request).await
    }

    async fn answer(&self, page: &Page, answer: Value) -> StatusCode {
        let body = json!({ "answer": answer });
        self.ask(page, Method::POST, "result", Some(body)).await.0
    }

    /// Nothing of a job is left: no page, and its secret opens nothing.
    async fn nothing_left_of(&self, page: &Page) {
        assert_eq!(self.host.open_count(), 0);
        assert_eq!(self.h.ctx.trading.jobs.open_count(), 0);
        for (method, tail) in ROUTES {
            let (s, _) = self.ask(page, method, tail, Some(json!({}))).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{}", tail);
        }
    }
}

const ROUTES: [(Method, &str); 4] = [
    (Method::GET, "spec"),
    (Method::GET, "bars"),
    (Method::POST, "here"),
    (Method::POST, "result"),
];

fn backtest() -> Arc<Probe> {
    Arc::new(Probe::new(Places::Backtest))
}

fn bounded(places: Places, change: impl FnOnce(&mut Bounds)) -> Arc<Probe> {
    let mut probe = Probe::new(places);
    change(&mut probe.bounds);
    Arc::new(probe)
}

#[tokio::test]
async fn a_page_gets_its_job_and_answers_once() {
    let app = App::new();
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(0).await;
    assert!(app.host.launches()[0]
        .page
        .starts_with("/openscript-job.html#run=backtest-"));

    let (s, v) = app.ask(&page, Method::GET, "spec", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v,
        json!({"status": "success", "kind": "backtest", "job": {"script": "version 1"}})
    );
    assert_eq!(app.ask(&page, Method::POST, "here", None).await.0, 200);
    assert_eq!(app.answer(&page, json!({"n": 1})).await, StatusCode::OK);
    // The first answer is the answer.
    assert_eq!(app.answer(&page, json!({"n": 2})).await, 403);
    assert_eq!(job.await.unwrap(), Ok(json!({"n": 1})));
    app.nothing_left_of(&page).await;
}

#[tokio::test]
async fn only_a_jobs_own_secret_opens_its_routes() {
    let app = App::new();
    let end = CancellationToken::new();
    let jobs = [app.start(backtest(), &end), app.start(backtest(), &end)];
    let (one, other) = (app.page(0).await, app.page(1).await);
    assert_ne!(one.token, other.token);
    for token in ["", "nonsense", other.token.as_str()] {
        let wrong = Page {
            id: one.id.clone(),
            token: token.into(),
        };
        for (method, tail) in ROUTES {
            let (s, _) = app.ask(&wrong, method, tail, Some(json!({}))).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{} with {:?}", tail, token);
        }
    }
    // Nor does a job's secret open a live run's channel.
    let request = Request::builder()
        .uri(format!("/openscript/runner/host/{}/spec", one.id))
        .header("x-runner-token", &one.token)
        .extension(InProcessRunnerCall)
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.h.json(request).await.0, StatusCode::FORBIDDEN);
    end.cancel();
    for job in jobs {
        assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    }
}

/// The routes are public and an answer may have 16 MB: a stranger's is refused
/// before any of it is read, and a page's own is read no further than its job's
/// answer may go.
#[tokio::test]
async fn a_strangers_body_is_not_read_and_a_pages_own_only_to_its_limit() {
    let app = App::new();
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(0).await;
    let send = |id: &str, token: &str| {
        let (body, asked) = counted_body(16);
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("/openscript/job/host/{id}/result"))
            .header("x-runner-token", token)
            .header("content-type", "application/json")
            .extension(InProcessRunnerCall)
            .body(body)
            .unwrap();
        (request, asked)
    };
    for (id, token) in [
        (page.id.as_str(), ""),
        (page.id.as_str(), "nonsense"),
        ("backtest-unknown", page.token.as_str()),
    ] {
        let (request, asked) = send(id, token);
        assert_eq!(app.h.json(request).await.0, StatusCode::FORBIDDEN);
        assert_eq!(asked.load(Ordering::SeqCst), 0, "{id} with {token:?}");
    }
    // Nothing a stranger sends ends the job.
    assert_eq!(app.ask(&page, Method::GET, "spec", None).await.0, 200);

    let (request, asked) = send(&page.id, &page.token);
    app.h.json(request).await;
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(job.await.unwrap(), Err(Stop::TooLarge));
}

/// Without a window the engine is in this process: a request from a socket is
/// not answered, whatever secret it has.
#[cfg(not(feature = "runner-window"))]
#[tokio::test]
async fn a_request_from_outside_reaches_no_job() {
    let app = App::new();
    let end = CancellationToken::new();
    let job = app.start(backtest(), &end);
    let page = app.page(0).await;
    for (method, tail) in ROUTES {
        let request = Request::builder()
            .method(method)
            .uri(format!("/openscript/job/host/{}/{}", page.id, tail))
            .header("accept", "application/json")
            .header("x-runner-token", &page.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.h.json(request).await.0, StatusCode::NOT_FOUND);
    }
    end.cancel();
    job.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn bars_come_from_historify_over_the_days_the_kind_names() {
    let app = App::new();
    store_days(&app.h, "SBIN", 12);
    store_days(&app.h, "INFY", 3);
    let probe = backtest();
    let end = CancellationToken::new();
    let job = app.start(probe.clone(), &end);
    let page = app.page(0).await;

    // 6 to 15 January, and the store ends on the 12th: nothing is filled in.
    let (s, v) = app.ask(&page, Method::GET, "bars?warm=0", None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let rows = v["data"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0]["timestamp"], FIRST_DAY + 5 * 86_400);
    assert_eq!(rows[6]["close"], 112.0);
    assert_eq!(v["source"], HISTORIFY);

    let (_, v) = app.ask(&page, Method::GET, "bars?warm=1", None).await;
    assert_eq!(v["data"].as_array().unwrap().len(), 12);
    let (_, v) = app
        .ask(&page, Method::GET, "bars?warm=1&symbol=INFY", None)
        .await;
    assert_eq!(v["data"].as_array().unwrap().len(), 3);

    let seen = probe.seen.lock().clone();
    let asked: Vec<_> = seen
        .iter()
        .map(|(a, _)| (a.series.symbol.as_str(), a.own, a.warm))
        .collect();
    assert_eq!(
        asked,
        [
            ("SBIN", true, false),
            ("SBIN", true, true),
            ("INFY", false, true)
        ]
    );
    end.cancel();
    job.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn bars_historify_does_not_have_come_from_the_broker() {
    use openalgo_desktop_lib::brokers::{mock::MockBroker, BrokerRegistry};
    use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
    use openalgo_desktop_lib::state::BrokerSession;
    use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
    let symbols = SymbolResolver::new();
    let mock = Arc::new(MockBroker::with_symbols("zerodha", symbols.clone()));
    let h = H::with_brokers(
        ist(2026, 10, 5, 10, 0),
        Arc::new(BrokerRegistry::with_symbols(symbols, vec![mock.clone()])),
    );
    h.ctx.load_symbol_cache(vec![broker_support::sbin()]);
    h.setup();
    h.session(true);
    let host = Arc::new(RecordingHost::new());
    h.ctx.trading.jobs.set_host(host.clone(), 4);
    let app = App { h, host };
    let probe = backtest();
    let end = CancellationToken::new();
    let job = app.start(probe.clone(), &end);
    let page = app.page(0).await;
    // Nobody is signed in at the broker: a sentence, and no bars made up.
    let (s, v) = app.ask(&page, Method::GET, "bars", None).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{}", v);
    assert_eq!(v["status"], "error");
    assert!(!v["message"].as_str().unwrap().is_empty());
    assert!(probe.seen.lock().is_empty());

    BrokerAuthService::persist(
        &app.h.ctx,
        &BrokerSession {
            broker_id: "zerodha".into(),
            auth_token: "mock-access-token".into(),
            feed_token: None,
            user_id: "AB1234".into(),
            user_name: None,
            authenticated_at: app.h.ctx.now(),
        },
    )
    .unwrap();
    mock.history_by_symbol
        .lock()
        .insert("SBIN".into(), days(12));
    let (s, v) = app.ask(&page, Method::GET, "bars", None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["source"], BROKER);
    assert!(!v["data"].as_array().unwrap().is_empty());
    end.cancel();
    job.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn more_bars_or_series_than_a_job_may_read_are_refused_and_not_cut() {
    let app = App::new();
    for symbol in ["SBIN", "A", "B", "C"] {
        store_days(&app.h, symbol, 12);
    }
    let end = CancellationToken::new();
    let job = app.start(bounded(Places::Backtest, |b| b.bars = 7), &end);
    let page = app.page(0).await;
    assert_eq!(app.ask(&page, Method::GET, "bars", None).await.0, 200);
    let (s, v) = app.ask(&page, Method::GET, "bars?warm=1", None).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(
        v["message"],
        "SBIN on NSE has 12 bars of D in that period, and one run may read 7. Use a longer interval or a shorter period."
    );
    for (symbol, answered) in [("A", true), ("B", true), ("C", false), ("A", true)] {
        let tail = format!("bars?symbol={}", symbol);
        let (s, v) = app.ask(&page, Method::GET, &tail, None).await;
        assert_eq!(s == StatusCode::OK, answered, "{}: {}", symbol, v);
    }
    // And no page asks for ever.
    for _ in 0..12 {
        app.ask(&page, Method::GET, "bars", None).await;
    }
    let (_, v) = app.ask(&page, Method::GET, "bars", None).await;
    assert_eq!(v["message"], "This script asked for bars too many times.");
    end.cancel();
    job.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn an_answer_larger_than_the_job_may_give_ends_it_without_one() {
    let app = App::new();
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(0).await;
    app.answer(&page, json!("x".repeat(1_001))).await;
    assert_eq!(job.await.unwrap(), Err(Stop::TooLarge));
    app.nothing_left_of(&page).await;

    // Larger than the host reads at all.
    let job = app.start(
        bounded(Places::Backtest, |b| b.answer_bytes = usize::MAX),
        &CancellationToken::new(),
    );
    let page = app.page(1).await;
    app.answer(&page, json!("x".repeat(16 * 1024 * 1024))).await;
    assert_eq!(job.await.unwrap(), Err(Stop::TooLarge));
}

#[tokio::test]
async fn what_the_host_says_of_a_job_it_stopped_is_told_apart() {
    let app = App::new();
    for (n, (said, stop)) in [
        (json!({"stopped": "memory"}), Stop::OutOfMemory),
        (json!({"stopped": "failed"}), Stop::Failed),
        (json!({}), Stop::Failed),
        (json!([1]), Stop::Failed),
    ]
    .into_iter()
    .enumerate()
    {
        let job = app.start(backtest(), &CancellationToken::new());
        let page = app.page(n).await;
        app.ask(&page, Method::POST, "result", Some(said)).await;
        assert_eq!(job.await.unwrap(), Err(stop));
    }
}

#[tokio::test]
async fn a_job_ends_with_whoever_asked_for_it() {
    let app = App::new();
    let end = CancellationToken::new();
    let job = app.start(backtest(), &end);
    let page = app.page(0).await;
    end.cancel();
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    app.nothing_left_of(&page).await;

    // Its owner is gone without a word.
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(1).await;
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    app.nothing_left_of(&page).await;

    // One that was ended before it began opens nothing.
    let job = app.start(backtest(), &end);
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    assert_eq!(app.host.launches().len(), 2);
}

#[tokio::test]
async fn signing_out_ends_every_job_and_none_begins_until_somebody_is_back() {
    let app = App::new();
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(0).await;
    AuthService::lock_everything(&app.h.ctx).await;
    assert_eq!(app.host.open_count(), 0);
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    app.nothing_left_of(&page).await;
    let job = app.start(backtest(), &CancellationToken::new());
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    assert_eq!(app.host.launches().len(), 1);

    app.h.session(true);
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(1).await;
    app.answer(&page, json!(1)).await;
    assert_eq!(job.await.unwrap(), Ok(json!(1)));
}

#[tokio::test]
async fn closing_the_app_ends_every_job_for_good() {
    let app = App::new();
    let job = app.start(backtest(), &CancellationToken::new());
    app.page(0).await;
    app.h.ctx.trading.jobs.shutdown();
    assert_eq!(app.host.open_count(), 0);
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    let job = app.start(backtest(), &CancellationToken::new());
    assert!(matches!(job.await.unwrap(), Err(Stop::NotStarted(_))));
    assert_eq!(app.host.launches().len(), 1);
}

#[tokio::test]
async fn a_page_that_cannot_be_opened_gives_its_place_back() {
    let app = App::new();
    for _ in 0..3 {
        app.host.refuse_next("No window.");
        let job = app.start(backtest(), &CancellationToken::new());
        let stop = job.await.unwrap().unwrap_err();
        assert_eq!(stop.sentence(), "No window.");
        assert_eq!(app.h.ctx.trading.jobs.open_count(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_job_ends_at_its_own_limit_and_never_later_than_the_hosts() {
    let app = App::new();
    for (n, (asked, got)) in [(60, 60), (3_600, 300)].into_iter().enumerate() {
        let job = app.start(
            bounded(Places::Look, |b| b.time = asked * SECOND),
            &CancellationToken::new(),
        );
        let begun = tokio::time::Instant::now();
        let page = app.page(n).await;
        // It works: its page says so all the time, and that is not an answer.
        let (ctx, here) = (app.h.ctx.clone(), page.clone());
        let saying = tokio::spawn(async move {
            while ctx.trading.jobs.page_here(&here.id, &here.token) {
                tokio::time::sleep(3 * SECOND).await;
            }
        });
        assert_eq!(job.await.unwrap(), Err(Stop::TimedOut(got * SECOND)));
        let took = begun.elapsed();
        assert!(
            took >= got * SECOND && took < (got + 2) * SECOND,
            "{:?}",
            took
        );
        app.nothing_left_of(&page).await;
        saying.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_gone_ends_its_job_long_before_the_limit() {
    let app = App::new();
    // It never asked for its job.
    let begun = tokio::time::Instant::now();
    let job = app.start(backtest(), &CancellationToken::new());
    assert_eq!(job.await.unwrap(), Err(Stop::Silent));
    assert!(begun.elapsed() < 33 * SECOND, "{:?}", begun.elapsed());
    assert_eq!(app.host.open_count(), 0);

    // It said it is there, and then no more.
    let begun = tokio::time::Instant::now();
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(1).await;
    assert!(app.h.ctx.trading.jobs.page_here(&page.id, &page.token));
    assert_eq!(job.await.unwrap(), Err(Stop::Silent));
    assert!(begun.elapsed() < 23 * SECOND, "{:?}", begun.elapsed());

    // One that runs in this process says nothing while it works, and is not
    // taken to be gone: its host tells when it ends.
    let job = app.start(backtest(), &CancellationToken::new());
    let page = app.page(2).await;
    assert!(app
        .h
        .ctx
        .trading
        .jobs
        .page_job(&page.id, &page.token)
        .is_some());
    assert_eq!(job.await.unwrap(), Err(Stop::TimedOut(60 * SECOND)));
}

/// Two backtests and two looks at once, and neither kind waits for the other.
#[tokio::test(start_paused = true)]
async fn each_kind_has_places_of_its_own() {
    for (full, free) in [
        (Places::Backtest, Places::Look),
        (Places::Look, Places::Backtest),
    ] {
        let app = App::new();
        let end = CancellationToken::new();
        let of = |places| Arc::new(Probe::new(places));
        let first = [app.start(of(full), &end), app.start(of(full), &end)];
        app.page(1).await;
        // No place: told at once, and nothing opened.
        let third = app.start(of(full), &end).await.unwrap();
        assert_eq!(third, Err(Stop::Busy(2)));
        assert_eq!(app.host.launches().len(), 2);

        let others = [app.start(of(free), &end), app.start(of(free), &end)];
        app.page(3).await;
        assert_eq!(app.host.open_count(), 4);

        // One that may wait gets the place that comes free.
        let waits = app.start(bounded(full, |b| b.wait = 30 * SECOND), &end);
        tokio::time::sleep(SECOND).await;
        assert_eq!(app.host.launches().len(), 4);
        let page = app.page(0).await;
        app.answer(&page, json!("done")).await;
        let page = app.page(4).await;
        app.answer(&page, json!("waited")).await;
        assert_eq!(waits.await.unwrap(), Ok(json!("waited")));

        // And one that waits no longer than it may.
        let second = app.start(of(full), &end);
        app.page(5).await;
        let begun = tokio::time::Instant::now();
        let late = app.start(bounded(full, |b| b.wait = 5 * SECOND), &end);
        assert_eq!(late.await.unwrap(), Err(Stop::Busy(2)));
        assert!(begun.elapsed() >= 5 * SECOND && begun.elapsed() < 7 * SECOND);
        end.cancel();
        for job in first.into_iter().chain(others).chain([second]) {
            let _ = job.await.unwrap();
        }
        assert_eq!(app.host.open_count(), 0);
    }
}

/// The live runs' host is another one, and no end of a job's touches it.
#[tokio::test]
async fn a_live_runs_page_is_not_a_jobs() {
    use openalgo_desktop_lib::trading::runner::host::Launch;
    let app = App::new();
    let live = Arc::new(RecordingHost::new());
    app.h.ctx.trading.runner.set_host(live.clone());
    live.open(&Launch {
        run_id: "openscript_a".into(),
        page: "/openscript-runner.html#run=openscript_a&token=x".into(),
        title: "a".into(),
        script: "a.oscript".into(),
    })
    .unwrap();
    let job = app.start(backtest(), &CancellationToken::new());
    app.page(0).await;
    assert_eq!((live.open_count(), app.host.open_count()), (1, 1));
    app.h.ctx.trading.jobs.end_all();
    assert_eq!(job.await.unwrap(), Err(Stop::Cancelled));
    assert_eq!((live.open_count(), app.host.open_count()), (1, 0));
}
