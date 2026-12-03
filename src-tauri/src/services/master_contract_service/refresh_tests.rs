//! A master contract refresh that fails keeps the symbols the trader had
//! (web openalgo#2515, #2516).
//!
//! The web emptied `symtoken` in one commit and inserted the new contract
//! in another, so a failed insert left the table empty, and the failure was
//! returned rather than raised, so the status read success and the next
//! login skipped the download. The desktop stores nothing until the whole
//! list is in hand and has rows, swaps it in with one transaction
//! (`db::sqlite::master_swap`, DB-01) and records a failure as an error,
//! without a download time. As in the web's tests, the broker's download is
//! replaced (the mock's) and the store is the real one.

use super::*;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::mock::MockBroker;
use crate::brokers::BrokerRegistry;
use crate::events::{Lane, Subscriber, Topic};
use crate::state::testing::TestCtx;
use chrono::TimeZone;

/// The brokers whose web tests these are (Angel's and Zerodha's swap
/// tests are the same four cases; Fyers' refresh, openalgo#2516, takes the
/// same path); the desktop refreshes every broker's master through this
/// one service.
const BROKERS: [&str; 3] = ["angel", "zerodha", "fyers"];

fn ist(day: u32, hour: u32) -> DateTime<Utc> {
    chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2026, 10, day, hour, 0, 0)
        .unwrap()
        .with_timezone(&Utc)
}

fn row(symbol: &str, token: &str, exchange: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: token.into(),
        expiry: String::new(),
        strike: -1.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

/// The same token on two exchanges: both rows must survive the swap.
fn new_rows() -> Vec<SymToken> {
    vec![
        row("NEW1", "101", "NSE"),
        row("NEW2", "101", "BSE"),
        row("NEW3", "102", "NSE"),
    ]
}

/// The `master_contract_download` pushes, as (status, message).
#[derive(Default)]
struct Pushes(Mutex<Vec<(String, String)>>);

#[async_trait::async_trait]
impl Subscriber for Pushes {
    fn name(&self) -> &'static str {
        "master-refresh-test"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![Topic::MasterContractDownload]
    }
    async fn handle(&self, event: Arc<Event>) {
        if let Event::MasterContractDownload {
            status, message, ..
        } = event.as_ref()
        {
            self.0.lock().push((status.clone(), message.clone()));
        }
    }
}

/// A broker whose master (OLD1, OLD2) was downloaded at 10:00 IST on
/// 3 October; the clock then stands at 09:00 the next day, when the next
/// refresh is due.
struct Refresh {
    t: TestCtx,
    broker: Arc<MockBroker>,
    pushes: Arc<Pushes>,
}

impl Refresh {
    async fn new(id: &'static str) -> Self {
        let broker = Arc::new(MockBroker::new(id));
        *broker.master.lock() = Some(Ok(vec![
            row("OLD1", "900001", "NSE"),
            row("OLD2", "900002", "NSE"),
        ]));
        let t = crate::state::testing::build(
            BrokerRegistry::with(vec![broker.clone() as Arc<dyn Broker>]),
            ist(3, 10),
        );
        let pushes = Arc::new(Pushes::default());
        t.ctx.bus.subscribe(pushes.clone(), Lane::Critical);
        let r = Self { t, broker, pushes };
        assert_eq!(r.refresh().await.unwrap(), 2);
        r.push(1).await;
        r.t.clock.set(ist(4, 9));
        r
    }

    async fn refresh(&self) -> Result<usize> {
        let broker: Arc<dyn Broker> = self.broker.clone();
        download(&self.t.ctx, &broker, &AuthToken::new("t")).await
    }

    /// The stored master's symbols.
    fn stored(&self) -> Vec<String> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let mut s: Vec<String> = symbol::load_symbols(&conn)
            .unwrap()
            .into_iter()
            .map(|r| r.symbol)
            .collect();
        s.sort();
        s
    }

    /// Whether `symbol` resolves in memory.
    fn loaded(&self, symbol: &str, exchange: &str) -> bool {
        self.t.ctx.symbols.token(symbol, exchange).is_some()
    }

    fn status(&self) -> mcs::StatusRow {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        mcs::get(&conn, self.broker.id(), self.t.ctx.now())
            .unwrap()
            .unwrap()
    }

    /// The `n`th push (from 1), once it has arrived.
    async fn push(&self, n: usize) -> (String, String) {
        for _ in 0..500 {
            if let Some(p) = self.pushes.0.lock().get(n - 1) {
                return p.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("master_contract_download push {} never came", n);
    }

    /// The old master is still stored and loaded, the status reads error
    /// (`message` in it and in the push), and no download is on record for
    /// today, so the next login downloads again.
    async fn kept(&self, message: &str) {
        let id = self.broker.id();
        assert_eq!(self.stored(), ["OLD1", "OLD2"], "{}: stored", id);
        assert!(self.loaded("OLD1", "NSE"), "{}: OLD1 left memory", id);
        assert!(!self.loaded("NEW1", "NSE"), "{}: NEW1 in memory", id);
        let status = self.status();
        assert_eq!(status.status, "error", "{}", id);
        assert!(!status.is_ready, "{}", id);
        assert!(
            status.message.contains(message),
            "{}: {}",
            id,
            status.message
        );
        let (pushed, text) = self.push(2).await;
        assert_eq!(pushed, "error", "{}", id);
        assert!(text.contains(message), "{}: {}", id, text);
        assert!(should_download(&self.t.ctx, id).unwrap().0, "{}", id);
    }
}

/// Web test/test_angel_master_contract_swap.py and
/// test/test_zerodha_master_contract_swap.py::test_a_failed_insert_rolls_back_to_the_old_symbols
/// (a failure while the new master is swapped in).
#[tokio::test]
async fn a_failed_insert_rolls_back_to_the_old_symbols() {
    for id in BROKERS {
        let r = Refresh::new(id).await;
        r.t.ctx
            .sqlite
            .conn()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER disk_full BEFORE UPDATE ON symtoken_owner
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();
        *r.broker.master.lock() = Some(Ok(new_rows()));
        assert!(r.refresh().await.is_err(), "{}", id);
        r.kept("").await;
    }
}

/// Web test/test_angel_master_contract_swap.py and
/// test/test_zerodha_master_contract_swap.py::test_a_file_with_no_rows_keeps_them
#[tokio::test]
async fn a_file_with_no_rows_keeps_them() {
    for id in BROKERS {
        let r = Refresh::new(id).await;
        *r.broker.master.lock() = Some(Ok(Vec::new()));
        let e = r.refresh().await.unwrap_err();
        assert!(e.client_message().contains("no usable rows"), "{}", id);
        r.kept("existing symbols were kept").await;
    }
}

/// Web test/test_angel_master_contract_swap.py and
/// test/test_zerodha_master_contract_swap.py::test_a_failed_download_keeps_them
#[tokio::test]
async fn a_failed_download_keeps_them() {
    for id in BROKERS {
        let r = Refresh::new(id).await;
        *r.broker.master.lock() = Some(Err(
            "Master contract download failed, keeping the existing symbols".into(),
        ));
        assert!(r.refresh().await.is_err(), "{}", id);
        r.kept("keeping the existing symbols").await;
    }
}

/// Web test/test_angel_master_contract_swap.py and
/// test/test_zerodha_master_contract_swap.py::test_a_good_refresh_replaces_every_row:
/// rows sharing a token across exchanges are all kept.
#[tokio::test]
async fn a_good_refresh_replaces_every_row() {
    for id in BROKERS {
        let r = Refresh::new(id).await;
        *r.broker.master.lock() = Some(Ok(new_rows()));
        assert_eq!(r.refresh().await.unwrap(), 3, "{}", id);
        assert_eq!(r.stored(), ["NEW1", "NEW2", "NEW3"], "{}", id);
        assert!(r.loaded("NEW2", "BSE") && r.loaded("NEW1", "NSE"), "{}", id);
        assert!(!r.loaded("OLD1", "NSE"), "{}", id);
        assert_eq!(r.status().status, "success", "{}", id);
        assert_eq!(r.push(2).await.0, "success", "{}", id);
        assert!(!should_download(&r.t.ctx, id).unwrap().0, "{}", id);
    }
}
