//! Shared harness for the sandbox integration tests: an in-memory sandbox
//! with a manual IST clock, a settable quote table, a symbol master seeded
//! like the web's `test/sandbox/conftest.py` (plus F&O, MCX, CDS, NCDEX and
//! crypto instruments), and an event recorder on a real event bus.

#![allow(dead_code)]

use chrono::NaiveDate;
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::events::{Event, EventBus, Lane, Subscriber, Topic};
use openalgo_desktop_lib::quantity::Quantity;
use openalgo_desktop_lib::sandbox::clock::{manual_clock_at, set_ist};
use openalgo_desktop_lib::sandbox::{
    OrderRequest, Quote, Sandbox, SandboxDeps, SandboxOptions, StaticQuoteSource, StaticSymbols,
    SymbolMeta, SymbolSource,
};
use parking_lot::Mutex;
use rust_decimal::Decimal;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

pub const USER: &str = "testuser";
/// A crypto contract of one coin, in whole lots (web `sandbox_ledger.COIN`).
pub const COIN: &str = "LEDGERCOINUSDFUT";
/// Crypto contracts of one coin, traded in lots of 0.01 and of 0.001.
pub const HUNDREDTHS: &str = "LEDGERCENTUSDFUT";
pub const THOUSANDTHS: &str = "LEDGERMILLIUSDFUT";

pub fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

pub fn symbols() -> StaticSymbols {
    let mut s = StaticSymbols::new();
    for sym in ["ZEEL", "RELIANCE", "SBIN", "INFY", "TCS", "HDFCBANK", "ITC"] {
        s.insert(sym, "NSE", SymbolMeta::default());
        s.insert(sym, "BSE", SymbolMeta::default());
    }
    let lot = |n: i64| SymbolMeta {
        lotsize: n.into(),
        ..SymbolMeta::default()
    };
    s.insert("NIFTY06OCT2622400CE", "NFO", lot(65));
    s.insert("NIFTY06OCT2622400PE", "NFO", lot(65));
    s.insert("NIFTY27OCT26FUT", "NFO", lot(65));
    s.insert("NIFTY27OCT2625000CE", "NFO", lot(65));
    s.insert("NIFTY03NOV2625000CE", "NFO", lot(65));
    s.insert("RELIANCE27OCT261400CE", "NFO", lot(500));
    s.insert("SENSEX07JAN2785000CE", "BFO", lot(20));
    s.insert("SENSEX5028JAN2728000CE", "BFO", lot(20));
    s.insert("CRUDEOIL19OCT26FUT", "MCX", lot(100));
    s.insert("USDINR29OCT26FUT", "CDS", lot(1));
    s.insert("GUARSEED10NOV26FUT", "NCDEX", lot(5));
    s.insert(
        "BTCUSD.P",
        "CRYPTO",
        SymbolMeta {
            contract_value: d("0.001"),
            ..SymbolMeta::default()
        },
    );
    s.insert(COIN, "CRYPTO", SymbolMeta::default());
    for (symbol, lot) in [(HUNDREDTHS, "0.01"), (THOUSANDTHS, "0.001")] {
        let lotsize = d(lot);
        s.insert(
            symbol,
            "CRYPTO",
            SymbolMeta {
                lotsize,
                ..SymbolMeta::default()
            },
        );
    }
    // A CoinDCX option: settled at 08:00 UTC on its expiry day.
    s.insert(
        "BTC27OCT26100000CE",
        "CRYPTO",
        SymbolMeta {
            settles_at: chrono::NaiveTime::from_hms_opt(13, 30, 0),
            ..SymbolMeta::default()
        },
    );
    s.insert(
        "SENSEX",
        "BSE_INDEX",
        SymbolMeta {
            expiry: NaiveDate::from_ymd_opt(2030, 1, 1),
            ..SymbolMeta::default()
        },
    );
    s
}

/// Records sandbox-related events.
#[derive(Default)]
pub struct Recorder {
    pub events: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl Subscriber for Recorder {
    fn name(&self) -> &'static str {
        "sandbox-test-recorder"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::OrderUpdate,
            Topic::SandboxOrderFilled,
            Topic::SandboxAutoSquareoff,
            Topic::SandboxT1Settlement,
            Topic::GttTriggered,
            Topic::GttExpired,
        ]
    }
    async fn handle(&self, event: Arc<Event>) {
        let detail = match &*event {
            Event::OrderUpdate(u) => format!("{}:{}", u.orderid, u.order_status),
            Event::Gtt { trigger_id, .. } => trigger_id.clone(),
            _ => String::new(),
        };
        self.events
            .lock()
            .push((event.topic().as_str().to_string(), detail));
    }
}

impl Recorder {
    pub fn topics(&self) -> Vec<String> {
        self.events.lock().iter().map(|(t, _)| t.clone()).collect()
    }

    pub fn count(&self, topic: &str) -> usize {
        self.events
            .lock()
            .iter()
            .filter(|(t, _)| t == topic)
            .count()
    }

    /// Order statuses announced for one order, in order.
    pub fn statuses(&self, orderid: &str) -> Vec<String> {
        self.events
            .lock()
            .iter()
            .filter(|(t, _)| t == "order.update")
            .filter_map(|(_, d)| {
                let (id, st) = d.split_once(':')?;
                (id == orderid).then(|| st.to_string())
            })
            .collect()
    }

    pub async fn wait_for(&self, topic: &str, n: usize) {
        for _ in 0..200 {
            if self.count(topic) >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!(
            "expected {n} '{topic}' events, saw {:?}",
            self.events.lock().clone()
        );
    }
}

pub struct Env {
    pub sb: Sandbox,
    pub clock: Arc<ManualClock>,
    pub quotes: Arc<StaticQuoteSource>,
    pub bus: Arc<EventBus>,
    pub rec: Arc<Recorder>,
    /// Folder of an on-disk `sandbox.db` ([`Env::on_disk`]), kept alive with
    /// the sandbox; `None` for an in-memory one.
    pub dir: Option<Arc<tempfile::TempDir>>,
}

impl Env {
    /// A fresh sandbox at an IST wall-clock time (`YYYY-MM-DD HH:MM:SS`).
    pub fn at(ist: &str) -> Self {
        Self::with_opts(ist, SandboxOptions::default())
    }

    pub fn with_opts(ist: &str, opts: SandboxOptions) -> Self {
        Self::build(
            manual_clock_at(ist),
            Arc::new(StaticQuoteSource::new()),
            opts,
            None,
        )
    }

    /// A fresh sandbox whose instruments come from `symbols` in place of
    /// the seeded [`symbols`] table, such as the app's own symbol master.
    pub fn with_symbols(ist: &str, symbols: Arc<dyn SymbolSource>) -> Self {
        Self::build_with(
            manual_clock_at(ist),
            Arc::new(StaticQuoteSource::new()),
            SandboxOptions::default(),
            None,
            symbols,
        )
    }

    /// A sandbox on a `sandbox.db` file in a fresh temporary folder, so it
    /// can be closed and opened again ([`Env::restart`]).
    pub fn on_disk(ist: &str, opts: SandboxOptions) -> Self {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        Self::build(
            manual_clock_at(ist),
            Arc::new(StaticQuoteSource::new()),
            opts,
            Some(dir),
        )
    }

    /// An app restart: stop this sandbox (engine and event bus) and open a
    /// new one on the same `sandbox.db`, with the same clock and quotes.
    pub async fn restart(self, opts: SandboxOptions) -> Self {
        let Env {
            sb,
            clock,
            quotes,
            bus,
            dir,
            ..
        } = self;
        assert!(dir.is_some(), "restart needs an on-disk sandbox");
        sb.shutdown().await;
        bus.shutdown(Duration::from_secs(1)).await;
        drop(sb);
        Self::build(clock, quotes, opts, dir)
    }

    fn build(
        clock: Arc<ManualClock>,
        quotes: Arc<StaticQuoteSource>,
        opts: SandboxOptions,
        dir: Option<Arc<tempfile::TempDir>>,
    ) -> Self {
        Self::build_with(clock, quotes, opts, dir, Arc::new(symbols()))
    }

    fn build_with(
        clock: Arc<ManualClock>,
        quotes: Arc<StaticQuoteSource>,
        opts: SandboxOptions,
        dir: Option<Arc<tempfile::TempDir>>,
        symbols: Arc<dyn SymbolSource>,
    ) -> Self {
        let bus = Arc::new(EventBus::new());
        let rec = Arc::new(Recorder::default());
        bus.subscribe(rec.clone(), Lane::Critical);
        let opts = SandboxOptions {
            user_id: USER.to_string(),
            quote_retry_delays: vec![Duration::ZERO, Duration::ZERO],
            ..opts
        };
        let deps = SandboxDeps {
            symbols,
            quotes: quotes.clone(),
            clock: clock.clone(),
            bus: Some(bus.clone()),
        };
        let sb = match &dir {
            Some(d) => Sandbox::open(&d.path().join("sandbox.db"), deps, opts).unwrap(),
            None => Sandbox::in_memory(deps, opts).unwrap(),
        };
        // These suites assert balances to the paisa, so they run with
        // brokerage and statutory charges off, as the web's margin and race
        // suites do (`prepare_databases`, openalgo#2496); a test that wants
        // them calls `charges(true)`.
        set_charges(&sb, false);
        Self {
            sb,
            clock,
            quotes,
            bus,
            rec,
            dir,
        }
    }

    /// Brokerage and statutory charges on or off for the next fill.
    pub fn charges(&self, on: bool) {
        set_charges(&self.sb, on);
    }

    pub fn set_time(&self, ist: &str) {
        set_ist(&self.clock, ist);
    }

    pub fn advance(&self, secs: i64) {
        self.clock.advance(chrono::Duration::seconds(secs));
    }

    pub fn ltp(&self, symbol: &str, exchange: &str, ltp: &str) {
        self.quotes.set_ltp(symbol, exchange, d(ltp));
    }

    pub fn quote(&self, symbol: &str, exchange: &str, q: Quote) {
        self.quotes.set(symbol, exchange, q);
    }

    pub async fn used(&self) -> Decimal {
        self.sb
            .funds_row()
            .await
            .unwrap()
            .map(|f| f.used_margin)
            .unwrap_or_default()
    }

    pub async fn available(&self) -> Decimal {
        self.sb
            .funds_row()
            .await
            .unwrap()
            .map(|f| f.available_balance)
            .unwrap_or_default()
    }

    pub async fn qty(&self, symbol: &str, exchange: &str, product: &str) -> Quantity {
        self.sb
            .position_row(symbol, exchange, product)
            .await
            .unwrap()
            .map(|p| p.quantity)
            .unwrap_or_default()
    }

    pub async fn status(&self, orderid: &str) -> String {
        self.sb
            .order_row(orderid)
            .await
            .unwrap()
            .map(|o| o.order_status.as_str().to_string())
            .unwrap_or_default()
    }

    pub async fn assert_margin_consistent(&self) {
        assert_eq!(
            self.sb.margin_discrepancy().await.unwrap(),
            Decimal::ZERO,
            "used_margin must equal the margin the books hold"
        );
    }

    pub async fn shutdown(self) {
        self.sb.shutdown().await;
        self.bus.shutdown(Duration::from_secs(1)).await;
    }
}

/// The charges switch, written as the settings page writes it.
pub fn set_charges(sb: &Sandbox, on: bool) {
    sb.db()
        .with_conn(|c| {
            openalgo_desktop_lib::sandbox::config::set_raw(
                c,
                "charges_enabled",
                if on { "true" } else { "false" },
                "2026-01-01 00:00:00.000000",
            )
        })
        .unwrap();
}

/// Build an order request.
pub fn req(
    symbol: &str,
    exchange: &str,
    action: &str,
    qty: impl Into<Quantity>,
    pt: &str,
    product: &str,
) -> OrderRequest {
    OrderRequest {
        symbol: symbol.into(),
        exchange: exchange.into(),
        action: action.into(),
        quantity: qty.into(),
        price: None,
        trigger_price: None,
        price_type: pt.into(),
        product: product.into(),
        strategy: "test".into(),
    }
}

pub fn limit(r: OrderRequest, price: &str) -> OrderRequest {
    OrderRequest {
        price: Some(d(price)),
        ..r
    }
}

pub fn trigger(r: OrderRequest, t: &str) -> OrderRequest {
    OrderRequest {
        trigger_price: Some(d(t)),
        ..r
    }
}

/// Place and return the order id (panics on refusal).
pub async fn place(env: &Env, r: OrderRequest) -> String {
    env.sb.place_order(r).await.unwrap().orderid
}
