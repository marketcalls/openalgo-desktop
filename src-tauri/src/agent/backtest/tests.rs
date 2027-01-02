//! A run put together without its engine: the page is played here and answers
//! what a test says. That the engine's own trades are the chart's is held by
//! `src/runner/backtestCases.test.ts` and `tests/it/agent_backtest.rs`.

use super::card::{chat_line, in_groups, page, rupees};
use super::costs::{self, Costs, Rates};
use super::figures::{self, Figures};
use super::job::Read;
use super::order::{warm_up_days, Order};
use super::report::{self, Owner};
use super::result::{Done, Outcome};
use super::{limits, notes, run, store, Ran};
use crate::agent::tools::testkit::master_rows;
use crate::brokers::BrokerRegistry;
use crate::services::auth_service::AuthService;
use crate::state::testing::{build, TestCtx};
use crate::state::AppState;
use crate::trading::runner::host::{fragment_of, Launch, RunnerHost};
use crate::trading::script_jobs::BarsQuery;
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Asia::Kolkata;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Weak};
use tokio_util::sync::CancellationToken;

/// A page that takes its job, reads its bars and gives the next of `answers`. With
/// none left it never answers.
pub(crate) struct Played {
    app: Weak<AppState>,
    answers: Mutex<VecDeque<Value>>,
    /// What each page was given.
    pub given: Arc<Mutex<Vec<Value>>>,
    open: Mutex<BTreeSet<String>>,
}

impl Played {
    /// Let `app`'s jobs run on such pages, two at once.
    pub(crate) fn on(app: &Arc<AppState>, answers: Vec<Value>) -> Arc<Played> {
        let host = Arc::new(Played {
            app: Arc::downgrade(app),
            answers: Mutex::new(answers.into()),
            given: Arc::default(),
            open: Mutex::default(),
        });
        app.trading.jobs.set_host(host.clone(), 2);
        host
    }
}

impl RunnerHost for Played {
    fn open(&self, launch: &Launch) -> Result<(), String> {
        self.open.lock().insert(launch.run_id.clone());
        let app = self.app.upgrade().unwrap();
        let (id, token) = fragment_of(&launch.page).unwrap();
        let Some(answer) = self.answers.lock().pop_front() else {
            return Ok(());
        };
        let given = self.given.clone();
        tokio::spawn(async move {
            let jobs = &app.trading.jobs;
            let job = jobs.page_job(&id, &token).unwrap();
            given.lock().push(job["job"].clone());
            let warm = BarsQuery {
                warm: true,
                ..BarsQuery::default()
            };
            let answer = match jobs.page_bars(&app, &id, &token, warm).await {
                Some(Ok(_)) => answer,
                Some(Err(why)) => json!({"outcome": "no_data", "message": why}),
                None => return,
            };
            jobs.page_answer(&id, &token, Ok(answer));
        });
        Ok(())
    }

    fn close(&self, run_id: &str) {
        self.open.lock().remove(run_id);
    }

    fn open_count(&self) -> usize {
        self.open.lock().len()
    }
}

/// 09:15 in India on a day of 2026, in epoch milliseconds.
fn at(month: u32, day: u32) -> i64 {
    at_time(month, day, 9, 15)
}

fn at_time(month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    let at = Kolkata.with_ymd_and_hms(2026, month, day, hour, minute, 0);
    at.single().unwrap().timestamp_millis()
}

fn date(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 9, 4, 30, 0).unwrap()
}

/// A signed-in trader with no broker and no stored bar.
pub(crate) fn app() -> TestCtx {
    let t = build(BrokerRegistry::new(), now());
    t.ctx.symbols.load(master_rows());
    AuthService::setup(&t.ctx, "trader", "t@example.com", "Str0ng!Passw0rd").unwrap();
    let session = t.ctx.sessions.create(t.ctx.now());
    let user = Some("trader".to_string());
    t.ctx.sessions.update(&session.id, |s| s.user = user);
    t
}

/// Daily bars of `symbol` from 1 January to 28 February 2026, in Historify.
pub(crate) fn store_days(app: &AppState, symbol: &str, exchange: &str) {
    let bars: Vec<crate::historify::db::Bar> = (0..59)
        .map(|i| crate::historify::db::Bar {
            timestamp: at(1, 1) / 1000 - (9 * 60 + 15) * 60 + i * 86_400,
            open: 800.0 + i as f64,
            high: 803.0 + i as f64,
            low: 799.0 + i as f64,
            close: 802.0 + i as f64,
            volume: 1_000,
            oi: 0,
        })
        .collect();
    let now = now().naive_utc();
    let write = |c: &_| crate::historify::db::upsert_bars(c, symbol, exchange, "D", &bars, now);
    app.historify.db.mutate(write).unwrap();
}

fn order() -> Order {
    Order {
        code: "version 1\nstrategy(\"Up\")".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        interval: "D".into(),
        start: date(1, 5),
        end: date(2, 20),
        capital: 100_000.0,
        size: Some(100.0),
        charges: true,
        benchmark: None,
    }
}

/// What the page answers of two long trades of a hundred shares: one made Rs 2,000
/// and one lost Rs 1,000.
pub(crate) fn two_trades() -> Value {
    json!({
        "outcome": "done", "title": "Up", "ownCharges": false, "warm": true, "assumed": false,
        "lot": 1, "summary": {"netProfit": 1000, "capital": 100_000},
        "declared": {"qty": 100, "qtyType": "units", "product": "overnight", "fillOn": "nextOpen"},
        "inputs": [{"name": "Size", "value": 100}],
        "trades": [
            [at(1, 6), at(1, 12), "long", 100, 800, 820, 2000, 0, "Up"],
            [at(1, 20), at(2, 3), "long", 100, 820, 810, -1000, 0, "Up"],
        ],
        "fills": [
            [0, at(1, 6), "entry", "buy", 100, 800, "Up"],
            [0, at(1, 12), "exit", "sell", 100, 820, "Target"],
            [1, at(1, 20), "entry", "buy", 100, 820, "Up"],
            [1, at(2, 3), "exit", "sell", 100, 810, ""],
        ],
        "equity": [
            [at(1, 5), 100_000, 0], [at(1, 6), 100_500, 80_500], [at(1, 12), 102_000, 0],
            [at(1, 20), 101_800, 81_800], [at(2, 3), 101_000, 0], [at(2, 20), 101_000, 0],
        ],
        "printed": [],
    })
}

/// [`two_trades`] with some of it different.
fn done_with(changes: Value) -> Done {
    let mut answer = two_trades();
    for (key, value) in changes.as_object().unwrap() {
        answer[key] = value.clone();
    }
    match serde_json::from_value(answer).unwrap() {
        Outcome::Done(done) => *done,
        other => panic!("{:?}", other),
    }
}

fn charged(t: &TestCtx, order: &Order, done: &Done) -> Costs {
    let conn = t.ctx.sqlite.conn().unwrap();
    let rates = Rates::read(&conn, order).unwrap().unwrap();
    costs::of(order, done, &rates)
}

fn figures_of(order: &Order, done: &Done, costs: &Costs) -> Figures {
    figures::of(done, costs, order.first_moment(), order.capital)
}

fn said(order: &Order, done: &Done, costs: &Costs, read: &Read) -> Vec<String> {
    let found = figures_of(order, done, costs);
    notes::of(order, done, read, costs, &found, None)
}

// ------------------------------------------------------------- the charges

/// Securities transaction tax is 0.1 percent of every delivery order and 0.025
/// percent of an intraday sale; stamp duty is 0.015 and 0.003 percent of a
/// purchase, each to the rupee on each order.
#[test]
fn shares_pay_delivery_rates_unless_opened_and_closed_in_a_day_of_an_intraday_strategy() {
    let t = app();
    let held = charged(&t, &order(), &done_with(json!({})));
    assert_eq!(held.lines.stt.to_string().parse::<f64>().unwrap(), 325.0);
    assert_eq!(
        held.lines.stamp_duty.to_string().parse::<f64>().unwrap(),
        24.0
    );
    let card = held.card.clone().unwrap();
    assert_eq!(card.name, "OpenAlgo's rate card");
    assert_eq!(card.billed_as.len(), 1, "{:?}", card);

    let (open, shut) = (at_time(1, 6, 9, 20), at_time(1, 6, 15, 5));
    let a_day = json!({
        "declared": {"qty": 100, "qtyType": "units", "product": "intraday"},
        "trades": [[open, shut, "long", 100, 800, 840, 4000, 0, "Up"]],
        "fills": [[0, open, "entry", "buy", 100, 800, "Up"], [0, shut, "exit", "sell", 100, 840, ""]],
        "summary": {"netProfit": 4000},
    });
    let intraday = Order {
        interval: "5m".into(),
        ..order()
    };
    let costs = charged(&t, &intraday, &done_with(a_day.clone()));
    assert_eq!(costs.lines.stt.to_string().parse::<f64>().unwrap(), 21.0);
    assert_eq!(
        costs.lines.stamp_duty.to_string().parse::<f64>().unwrap(),
        2.0
    );
    assert_ne!(costs.card.unwrap().billed_as, card.billed_as);

    // The same trade of a strategy that holds overnight, and of daily bars.
    let mut held = a_day.clone();
    held["declared"]["product"] = json!("overnight");
    let costs = charged(&t, &intraday, &done_with(held));
    assert_eq!(costs.lines.stt.to_string().parse::<f64>().unwrap(), 164.0);
    let costs = charged(&t, &order(), &done_with(a_day));
    assert_eq!(costs.lines.stt.to_string().parse::<f64>().unwrap(), 164.0);
}

/// Every charge is of the trade whose fill paid it, and nothing of it is lost.
#[test]
fn each_trade_pays_for_its_own_fills() {
    let t = app();
    let costs = charged(&t, &order(), &done_with(json!({})));
    let [first, second] = costs.per_trade[..] else {
        panic!("{:?}", costs.per_trade)
    };
    assert!(first > 162.0 && second > 163.0, "{} {}", first, second);
    assert!((first + second - costs.total()).abs() < 1e-6);
    let at: f64 = costs.at.iter().map(|(_, cost)| cost).sum();
    assert!((at - costs.total()).abs() < 1e-6);
}

#[test]
fn an_index_has_no_rates_and_a_future_has_one_segment() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let of = |symbol: &str, exchange: &str| {
        let order = Order {
            symbol: symbol.into(),
            exchange: exchange.into(),
            ..order()
        };
        Rates::read(&conn, &order).unwrap().is_some()
    };
    assert!(!of("NIFTY", "NSE_INDEX"));
    assert!(of("NIFTY27OCT26FUT", "NFO"));
}

// ------------------------------------------------------------- the figures

#[test]
fn the_profit_before_charges_is_the_charts_and_after_them_what_is_left() {
    let t = app();
    let (order, done) = (order(), done_with(json!({})));
    let costs = charged(&t, &order, &done);
    let found = figures_of(&order, &done, &costs);
    let of = |name: &str| found.metrics[name].as_f64().unwrap();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{} {}", a, b);
    assert_eq!(of("net_profit_before_charges"), 1000.0);
    near(of("net_profit"), 1000.0 - costs.total());
    near(of("total_costs"), costs.total());
    near(of("end_equity"), 101_000.0 - costs.total());
    near(
        of("total_return_pct"),
        ((1000.0 - costs.total()) / 1000.0 * 100.0).round() / 100.0,
    );
    assert_eq!(of("turnover"), 325_000.0);
    assert_eq!(found.metrics["trades"], json!(2));
    assert_eq!(found.metrics["open_trades"], json!(0));
    assert_eq!(of("win_rate_pct"), 50.0);
    // Two of the six bars ended with something held.
    assert_eq!(of("exposure_pct"), 33.33);
    near(of("average_win"), 2000.0 - costs.per_trade[0]);
    near(of("average_loss"), -1000.0 - costs.per_trade[1]);
    // The deepest fall is from the day the first trade closed, its exit paid.
    let high = 102_000.0 - costs.per_trade[0];
    near(of("max_drawdown_amount"), of("end_equity") - high);
    assert_eq!(of("max_drawdown_days"), 39.0);

    let trade = &found.trades[1];
    assert_eq!(trade.entry_time, "2026-01-20 09:15");
    assert_eq!((trade.side, trade.gross_pnl), ("long", -1000.0));
    assert_eq!(trade.exit_reason, "no tag");
    assert_eq!(found.trades[0].exit_reason, "Target");
    assert_eq!(found.by_exit_reason["Target"], 1);
}

/// January and February each end where the account stood then.
#[test]
fn months_and_years_are_returns_on_what_the_one_before_left() {
    let (order, done) = (order(), done_with(json!({})));
    let found = figures_of(&order, &done, &Costs::none(&done));
    let share = |month| (found.monthly[&(2026, month)] * 1e6).round() / 1e6;
    assert_eq!(share(1), 0.018);
    assert_eq!(
        share(2),
        ((101_000.0 / 101_800.0 - 1.0) * 1e6_f64).round() / 1e6
    );
    assert_eq!((found.yearly[&2026] * 1e6).round() / 1e6, 0.01);
}

/// What does not exist is nothing, never a number.
#[test]
fn a_run_without_a_trade_has_no_ratio() {
    let none = json!({
        "trades": [], "fills": [], "summary": {"netProfit": 0},
        "equity": [[at(1, 5), 100_000, 0], [at(1, 6), 100_000, 0]],
    });
    let done = done_with(none);
    let costs = Costs::none(&done);
    let found = figures_of(&order(), &done, &costs);
    for name in [
        "cagr_pct",
        "win_rate_pct",
        "profit_factor",
        "expectancy",
        "sharpe",
        "sortino",
        "calmar",
        "average_win",
        "largest_loss",
    ] {
        assert_eq!(found.metrics[name], Value::Null, "{}", name);
    }
    assert_eq!(found.metrics["trades"], json!(0));
    let notes = said(&order(), &done, &costs, &Read::default());
    assert_eq!(notes, ["It made no trade in this period."]);
}

// --------------------------------------------------------------- the notes

#[test]
fn what_a_trader_has_to_know_stands_beside_the_result() {
    let t = app();
    let (order, read) = (order(), Read::default());
    let clean = done_with(json!({}));
    let costs = charged(&t, &order, &clean);
    assert_eq!(said(&order, &clean, &costs, &read), Vec::<String>::new());

    let first = |done: &Done, order: &Order, read: &Read| {
        let costs = charged(&t, order, done);
        said(order, done, &costs, read).join("\n")
    };
    let cold = done_with(json!({"warm": false}));
    assert!(first(&cold, &order, &read).contains("no \"Trade from\" input"));

    let mut short = two_trades()["trades"].clone();
    short[0][2] = json!("short");
    let short = done_with(json!({ "trades": short }));
    let text = first(&short, &order, &read);
    assert!(text.starts_with("1 trade was short and carried past the day."));

    let day = json!({"qty": 100, "qtyType": "units", "product": "intraday"});
    let intraday = done_with(json!({ "declared": day }));
    let of_minutes = Order {
        interval: "5m".into(),
        ..order.clone()
    };
    let text = first(&intraday, &of_minutes, &read);
    assert!(text.starts_with("2 trades were held past the day, although"));

    let large = json!([[at(1, 5), 100_000, 0], [at(1, 6), 100_000, 250_000]]);
    let text = first(&done_with(json!({ "equity": large })), &order, &read);
    assert!(text.starts_with("It held up to 2.5 times what the account was worth."));

    let stored = done_with(json!({"assumed": true}));
    assert!(first(&stored, &order, &read).contains("a usual one stood in"));

    let gap = Read {
        gaps: vec![(date(1, 12), date(1, 27))],
        ..Read::default()
    };
    let text = first(&clean, &order, &gap);
    assert!(text.contains("(2026-01-12 to 2026-01-27). Nothing was filled in"));

    let free = Order {
        charges: false,
        ..order.clone()
    };
    let notes = said(&free, &clean, &Costs::none(&clean), &read);
    assert!(notes[0].starts_with("No charges are taken, as asked."));
    let own = done_with(json!({"ownCharges": true}));
    let notes = said(&order, &own, &Costs::none(&own), &read);
    assert!(notes[0].starts_with("The charges are the commission the strategy declares"));
}

// ------------------------------------------------------------- the limits

/// The web's own numbers (`warm_up_days`).
#[test]
fn a_run_reads_the_days_its_indicators_need_before_the_first() {
    assert_eq!(warm_up_days("D"), 800);
    assert_eq!(warm_up_days("5m"), 19);
    assert_eq!(warm_up_days("1h"), 147);
    assert_eq!(warm_up_days("W"), 3650);
}

#[test]
fn a_period_that_cannot_end_in_time_is_refused_with_what_would_fit() {
    let fits = order();
    assert_eq!(limits::too_long(&fits), None);
    let years = Order {
        interval: "1m".into(),
        start: NaiveDate::from_ymd_opt(2016, 1, 1).unwrap(),
        ..order()
    };
    let why = limits::too_long(&years).unwrap();
    assert!(why.contains("ends within 90 seconds"), "{}", why);
    assert!(
        why.contains("Use a longer interval, or a period of at most "),
        "{}",
        why
    );
    // What it offers does fit.
    let days: i64 = ["years", "months", "days"]
        .iter()
        .zip([365, 30, 1])
        .find_map(|(unit, each)| {
            let before = why.strip_suffix(&format!(" {}.", unit))?;
            Some(before.rsplit(' ').next()?.parse::<i64>().ok()? * each)
        })
        .unwrap();
    let offered = Order {
        start: date(2, 20) - chrono::Days::new(u64::try_from(days).unwrap()),
        ..years
    };
    assert_eq!(limits::too_long(&offered), None, "{}", why);
}

// ----------------------------------------------------------------- the run

#[tokio::test]
async fn a_run_gets_the_bars_from_historify_and_its_answer_is_read() {
    let t = app();
    store_days(&t.ctx, "SBIN", "NSE");
    let pages = Played::on(&t.ctx, vec![two_trades()]);
    let cancel = CancellationToken::new();
    let Ran::Done(done, read) = run(&t.ctx, &order(), &cancel).await else {
        panic!("not done")
    };
    assert_eq!((done.trades.len(), done.fills.len()), (2, 4));
    assert_eq!((read.source, read.bars), ("Historify", 51));
    assert_eq!(
        (read.first, read.last),
        (Some(date(1, 1)), Some(date(2, 20)))
    );
    assert!(read.gaps.is_empty());

    let given = pages.given.lock()[0].clone();
    assert_eq!(given["script"], order().code);
    assert_eq!(given["from"], json!(at_time(1, 5, 0, 0)));
    assert_eq!(given["to"], json!(at_time(2, 21, 0, 0) - 1));
    assert_eq!(given["capital"], json!(100_000.0));
    assert_eq!(given["size"], json!(100.0));
    assert_eq!(given["facts"]["status"], "success");
    // Nothing of the account is among what a script's page is given.
    let keys: Vec<&String> = given.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["capital", "exchange", "facts", "from", "interval", "script", "size", "symbol", "to"]
    );
    assert_eq!(pages.open_count(), 0);
}

#[tokio::test]
async fn each_way_a_run_ends_without_a_result_is_told_apart() {
    let t = app();
    store_days(&t.ctx, "SBIN", "NSE");
    let wrong = json!({"outcome": "code", "problems": [
        {"message": "nope is not defined.", "line": 2, "code": "OS2001", "fix": "Define it.", "source": "plot(nope)"},
    ]});
    let failed = json!({"outcome": "stopped", "printed": ["before"], "stop": {
        "code": "OS4008", "title": "Outside the table", "fix": null, "line": 3,
        "barTime": at(1, 6),
    }});
    Played::on(&t.ctx, vec![wrong, failed, json!({"outcome": "other"})]);
    let cancel = CancellationToken::new();
    let of = |order: Order| {
        let (app, cancel) = (t.ctx.clone(), cancel.clone());
        async move { run(&app, &order, &cancel).await }
    };
    match of(order()).await {
        Ran::Code(problems) => assert_eq!(
            problems[0].sentence(),
            "line 2: nope is not defined. (OS2001)\n    plot(nope)\n  Fix: Define it."
        ),
        other => panic!("{:?}", other),
    }
    match of(order()).await {
        Ran::Stopped(stopped) => {
            assert_eq!(
                stopped.stop.problem().sentence(),
                "line 3: Outside the table (on the bar of 2026-01-06 09:15) (OS4008)"
            );
            assert_eq!(stopped.printed, ["before"]);
        }
        other => panic!("{:?}", other),
    }
    assert!(matches!(of(order()).await, Ran::Not(_)));
    // No broker and nothing stored: the sentence says so, and nothing was run.
    Played::on(&t.ctx, vec![two_trades()]);
    let missing = Order {
        symbol: "INFY".into(),
        ..order()
    };
    assert!(matches!(of(missing).await, Ran::NoBars(why) if !why.is_empty()));
}

/// The web's two at once, and Stop.
#[tokio::test]
async fn a_third_run_is_refused_at_once_and_stop_ends_the_others() {
    let t = app();
    store_days(&t.ctx, "SBIN", "NSE");
    let pages = Played::on(&t.ctx, vec![]);
    let cancel = CancellationToken::new();
    let two: Vec<_> = (0..2)
        .map(|_| {
            let (app, cancel) = (t.ctx.clone(), cancel.clone());
            tokio::spawn(async move { run(&app, &order(), &cancel).await })
        })
        .collect();
    while pages.open_count() < 2 {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    match run(&t.ctx, &order(), &cancel).await {
        Ran::Not(why) => assert_eq!(
            why,
            "2 backtests are running already. Run this one again in a minute; nothing was run."
        ),
        other => panic!("{:?}", other),
    }
    cancel.cancel();
    for one in two {
        assert!(matches!(one.await.unwrap(), Ran::Cancelled));
    }
    assert_eq!(pages.open_count(), 0);
}

// -------------------------------------------------------------- the report

async fn reported(t: &TestCtx, order: &Order, since: u64) -> report::Report {
    let done = Box::new(done_with(json!({})));
    let owner = Owner {
        user: "trader",
        since,
    };
    report::of(&t.ctx, owner, order, done, Read::default())
        .await
        .unwrap()
}

fn kept(t: &TestCtx, id: &str, file: &str) -> Option<String> {
    let found = store::read(&t.ctx.data_dir, "trader", id, file).unwrap();
    found.map(|bytes| String::from_utf8(bytes).unwrap())
}

#[tokio::test]
async fn a_report_keeps_the_run_and_its_card_names_both_results() {
    let t = app();
    // Made here, so that no text of the repository reads as a key.
    let key = format!("sk-proj-{}", "aB3".repeat(12));
    store_days(&t.ctx, "NIFTY", "NSE_INDEX");
    let order = Order {
        benchmark: Some("NIFTY".into()),
        code: format!("version 1\n// api_key = \"{}\"", key),
        ..order()
    };
    let report = reported(&t, &order, 0).await;
    let id = report.run_id.clone().unwrap();
    let spec = &report.spec;
    assert_eq!(spec["tearsheet_url"], json!(page(&id)));
    assert_eq!(
        spec["trades_url"],
        json!(format!("/agent/api/backtests/{}/trades", id))
    );
    assert_eq!(spec["metrics"]["net_profit_before_charges"], json!(1000.0));
    assert!(spec["metrics"]["net_profit"].as_f64().unwrap() < 700.0);
    assert_eq!(spec["rate_card"]["name"], "OpenAlgo's rate card");
    assert!(spec["rate_card"]["as_of"].as_str().unwrap().len() == 10);
    assert_eq!(spec["position_size"], "100 shares per trade");
    assert_eq!(spec["markers"].as_array().unwrap().len(), 4);
    assert_eq!(spec["benchmark"], "NIFTY");
    // From 806 on 5 January to 852 on 20 February.
    assert_eq!(report.told.benchmark_return_pct, Some(5.71));
    assert_eq!(spec["best_trades"][0]["entry_reason"], "Up");
    assert_eq!(report.told.warnings, Vec::<String>::new());

    // A key the model wrote into the code is in nothing shown or kept.
    assert!(!spec["code"].as_str().unwrap().contains(&key));
    let page: Value = serde_json::from_str(&kept(&t, &id, store::RESULT).unwrap()).unwrap();
    assert!(!page.to_string().contains(&key));
    assert_eq!(page["trades_in_all"], json!(2));
    assert_eq!(page["metrics"]["trades"], json!(2));
    let trades = kept(&t, &id, store::TRADES).unwrap();
    assert_eq!(trades.lines().count(), 3);
    assert!(trades.starts_with("entry_time,exit_time,side,quantity,"));
}

/// A run that was still going when everything was removed leaves nothing: it is
/// shown in words, without a card or a page.
#[tokio::test]
async fn a_run_from_before_an_erase_is_not_kept() {
    let t = app();
    t.ctx.agent.forget_pages_and_backtests(&t.ctx);
    let report = reported(&t, &order(), 0).await;
    assert_eq!(report.run_id, None);
    assert!(report.spec.is_empty());
    assert!(!t.ctx.data_dir.join(store::FOLDER).exists());
    assert_eq!(report.told.metrics["trades"], json!(2));
}

#[tokio::test]
async fn a_benchmark_without_bars_is_said_and_the_run_has_none() {
    let t = app();
    let order = Order {
        benchmark: Some("NIFTY".into()),
        ..order()
    };
    let report = reported(&t, &order, 0).await;
    assert_eq!(report.told.benchmark_return_pct, None);
    assert_eq!(
        report.told.warnings,
        ["The benchmark NIFTY had no daily bars for the period, so the run has none."]
    );
}

/// What a script names its orders is its own text: a spreadsheet must not run it.
#[tokio::test]
async fn a_tag_that_reads_as_a_formula_is_text_in_the_trades_file() {
    let t = app();
    let mut trades = two_trades()["trades"].clone();
    trades[0][8] = json!("=HYPERLINK(\"http://x\")");
    let done = Box::new(done_with(json!({ "trades": trades })));
    let owner = Owner {
        user: "trader",
        since: 0,
    };
    let report = report::of(&t.ctx, owner, &order(), done, Read::default()).await;
    let id = report.unwrap().run_id.unwrap();
    let file = kept(&t, &id, store::TRADES).unwrap();
    assert!(
        file.contains("\"'=HYPERLINK(\"\"http://x\"\")\""),
        "{}",
        file
    );
}

// ---------------------------------------------------------------- the card

/// The web's `test_rupees_are_grouped_the_indian_way`.
#[test]
fn rupees_are_grouped_the_indian_way() {
    for (value, shown) in [
        (json!(106069), "Rs 1,06,069"),
        (json!(-432562.5), "Rs -4,32,562"),
        (json!(12345678.9), "Rs 1,23,45,679"),
        (json!(999), "Rs 999"),
        (Value::Null, "Rs -"),
    ] {
        assert_eq!(rupees(Some(&value)), shown);
    }
    assert_eq!(in_groups("100000".into()), "1,00,000");
    assert_eq!(in_groups("20000".into()), "20,000");
}

/// The web's `test_a_chat_app_gets_the_card_as_a_line_with_the_tearsheet_link`.
#[test]
fn a_chat_app_gets_the_card_as_a_line_with_the_tearsheet_link() {
    let shown = json!({
        "strategy": "SupertrendLong", "exchange": "NSE", "symbol": "SBIN", "interval": "D",
        "period": {"start": "2021-01-01", "end": "2025-12-31"}, "capital": 1_000_000,
        "metrics": {
            "net_profit": 667088.94, "total_return_pct": 66.71, "cagr_pct": 10.77,
            "max_drawdown_pct": -27.3, "trades": 17, "win_rate_pct": 47.06,
        },
        "tearsheet_url": page("20261211-101010-000001-abcdef"),
    });
    let line = chat_line(shown.as_object().unwrap(), "https://algo.example.in/");
    assert_eq!(
        line,
        "Backtest of SupertrendLong on NSE:SBIN, D, 2021-01-01 to 2025-12-31, capital Rs 10,00,000.\n\
         Net profit Rs 6,67,089 (66.71%), CAGR 10.77%, max drawdown -27.30%, 17 trades, win rate 47.06%.\n\
         Tearsheet: https://algo.example.in/agent/backtests/20261211-101010-000001-abcdef"
    );
}
