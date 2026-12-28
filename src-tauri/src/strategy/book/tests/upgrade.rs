//! The book of an older version: the migration, and which mode its rows are
//! given (web `test_migrate_strategy_book_modes.py`).

use super::{Kit, LIVE, SANDBOX};
use crate::db::sqlite::logs::LogsDb;
use crate::db::sqlite::migrations::run_migrations;
use crate::sandbox::SandboxDb;
use crate::strategy::book::schema;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const STAMP: &str = "2026-12-20 10:15:00.000000";
const SANDBOX_ID: &str = "26122036900000";
/// The form Noren brokers use, which is the sandbox's own.
const NOREN_ID: &str = "26122000329676";
const BROKER_ID: &str = "261220000989443";

/// An installation from before the modes were kept apart.
struct Install {
    kit: Kit,
    logs: LogsDb,
    sandbox: SandboxDb,
    dir: tempfile::TempDir,
}

impl Install {
    fn new() -> Self {
        let kit = Kit::new();
        let dir = tempfile::tempdir().unwrap();
        // The tables as 1.0.15 made them, beside everything else it has.
        let conn = kit.db.conn().unwrap();
        conn.execute_batch(
            "DROP TABLE strategy_order_tags;
             DROP TABLE strategy_pending_fills;
             DROP TABLE strategy_positions;
             DROP TABLE strategy_carried_legs;
             DELETE FROM migrations WHERE name LIKE '111_strategy_book_modes%';",
        )
        .unwrap();
        schema::migrate(&conn).unwrap();
        drop(conn);
        Self {
            logs: LogsDb::new(&dir.path().join("logs.db")).unwrap(),
            sandbox: SandboxDb::open_in_memory().unwrap(),
            kit,
            dir,
        }
    }

    fn run(&self, sql: &str, values: impl rusqlite::Params) {
        self.kit.db.conn().unwrap().execute(sql, values).unwrap();
    }

    fn leg(&self, strategy: &str) {
        self.leg_of(strategy, 10.0, 100.0, 0.0);
    }

    fn leg_of(&self, strategy: &str, quantity: f64, average: f64, realized: f64) {
        self.run(
            "INSERT INTO strategy_positions (id, user_id, strategy, symbol, exchange, product, \
             quantity, average_price, realized_pnl, today_realized_pnl, trade_date, updated_at) \
             VALUES ((SELECT COALESCE(MAX(id), 40) + 1 FROM strategy_positions), 'trader', ?1, 'SBIN', \
             'NSE', 'CNC', ?2, ?3, ?4, 0, '2026-12-20', ?5)",
            params![strategy, quantity, average, realized, STAMP],
        );
    }

    fn tag(&self, strategy: &str, orderid: &str) {
        self.tag_of(strategy, orderid, 10.0);
    }

    fn tag_of(&self, strategy: &str, orderid: &str, filled: f64) {
        self.run(
            "INSERT INTO strategy_order_tags (orderid, user_id, strategy, symbol, exchange, \
             product, applied_quantity, created_at) VALUES (?1, 'trader', ?2, 'SBIN', 'NSE', 'CNC', \
             ?3, ?4)",
            params![orderid, strategy, filled, STAMP],
        );
    }

    fn sandbox_order(&self, strategy: &str, orderid: &str) {
        self.sandbox
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO sandbox_orders (orderid, user_id, strategy, symbol, exchange, \
                     action, quantity, price_type, product, order_status, pending_quantity, \
                     order_timestamp, update_timestamp) VALUES (?1, 'trader', ?2, 'SBIN', 'NSE', \
                     'BUY', 10, 'MARKET', 'CNC', 'complete', 0, ?3, ?3)",
                    params![orderid, strategy, "2026-12-20 10:15:00"],
                )
            })
            .unwrap();
    }

    fn request(strategy: &str) -> Value {
        json!({"strategy": strategy, "symbol": "SBIN"})
    }

    fn logged_live(&self, strategy: &str, orderid: &str, call: &str) {
        let answer = json!({"status": "success", "orderid": orderid});
        let request = Self::request(strategy);
        self.logs.insert_order_log(call, &request, &answer).unwrap();
    }

    fn logged_sandbox(&self, strategy: &str, orderid: &str) {
        let answer = json!({"status": "success", "orderid": orderid});
        let request = Self::request(strategy);
        self.logs
            .insert_analyzer_log("placeorder", &request, &answer)
            .unwrap();
    }

    fn migrate(&self) {
        run_migrations(&self.kit.db.conn().unwrap()).unwrap();
    }

    /// Update the app: the migration at the start, and the sorting after it.
    fn update(&self) {
        self.migrate();
        self.sort();
    }

    fn sort(&self) {
        let sorted = self.kit.book.sort_undecided(&self.logs, &self.sandbox);
        sorted.unwrap();
    }

    fn rows(&self, table: &str, columns: &str) -> Vec<String> {
        let conn = self.kit.db.conn().unwrap();
        let sql = format!("SELECT json_array({columns}) FROM {table} ORDER BY id");
        let mut read = conn.prepare(&sql).unwrap();
        let rows = read.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    }

    fn modes(&self, table: &str, key: &str) -> BTreeMap<String, String> {
        let conn = self.kit.db.conn().unwrap();
        let sql = format!("SELECT {key}, mode FROM {table}");
        let mut read = conn.prepare(&sql).unwrap();
        let rows = read.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    }

    fn leg_modes(&self) -> BTreeMap<String, String> {
        self.modes("strategy_positions", "strategy")
    }

    fn tag_modes(&self) -> BTreeMap<String, String> {
        self.modes("strategy_order_tags", "orderid")
    }
}

fn modes<const N: usize>(expected: [(&str, &str); N]) -> BTreeMap<String, String> {
    expected
        .map(|(key, mode)| (key.to_string(), mode.to_string()))
        .into()
}

#[test]
fn a_row_goes_to_the_mode_every_record_of_it_names() {
    let install = Install::new();
    install.leg("Sandbox only");
    install.tag("Sandbox only", SANDBOX_ID);
    install.sandbox_order("Sandbox only", SANDBOX_ID);
    install.leg("Live only");
    install.tag("Live only", BROKER_ID);
    install.update();
    assert_eq!(
        install.leg_modes(),
        modes([("Sandbox only", "sandbox"), ("Live only", "live")])
    );
    assert_eq!(
        install.tag_modes(),
        modes([(SANDBOX_ID, "sandbox"), (BROKER_ID, "live")])
    );
}

#[test]
fn a_leg_traded_in_both_modes_is_undecided_and_counts_in_both() {
    let install = Install::new();
    install.leg("Both");
    install.tag("Both", SANDBOX_ID);
    install.sandbox_order("Both", SANDBOX_ID);
    install.tag("Both", BROKER_ID);
    install.update();
    assert_eq!(install.leg_modes(), modes([("Both", "undecided")]));
    assert_eq!(
        install.tag_modes(),
        modes([(SANDBOX_ID, "sandbox"), (BROKER_ID, "live")])
    );
    for mode in [LIVE, SANDBOX] {
        assert_eq!(install.kit.leg(mode, "Both"), (10.0, 100.0, 0.0));
    }
}

#[test]
fn a_leg_with_no_record_left_is_undecided() {
    let install = Install::new();
    install.leg("Unknown");
    install.update();
    assert_eq!(install.leg_modes(), modes([("Unknown", "undecided")]));
}

/// Its id has the sandbox's form, so the id alone proves nothing.
#[test]
fn a_noren_order_is_live_by_the_order_log_and_undecided_without_it() {
    let install = Install::new();
    install.leg("Logged");
    install.tag("Logged", NOREN_ID);
    install.logged_live("Logged", NOREN_ID, "placeorder");
    install.leg("Not logged");
    install.tag("Not logged", "26122000329677");
    install.update();
    assert_eq!(
        install.leg_modes(),
        modes([("Logged", "live"), ("Not logged", "undecided")])
    );
    assert_eq!(
        install.tag_modes(),
        modes([(NOREN_ID, "live"), ("26122000329677", "undecided")])
    );
}

#[test]
fn sandbox_trades_wiped_by_a_reset_are_still_known_from_the_analyzer_log() {
    let install = Install::new();
    install.leg("Reset since");
    install.tag("Reset since", BROKER_ID);
    install.logged_sandbox("Reset since", SANDBOX_ID);
    install.update();
    assert_eq!(install.leg_modes(), modes([("Reset since", "undecided")]));
}

#[test]
fn a_leg_whose_tags_have_expired_is_decided_by_the_order_log() {
    let install = Install::new();
    install.leg("Held for months");
    install.logged_live("Held for months", BROKER_ID, "placeorder");
    install.update();
    assert_eq!(install.leg_modes(), modes([("Held for months", "live")]));
}

#[test]
fn a_status_query_is_no_evidence_of_the_mode_an_order_was_sent_in() {
    let install = Install::new();
    install.leg("Asked about");
    install.tag("Asked about", NOREN_ID);
    install.logged_live("Asked about", NOREN_ID, "orderstatus");
    install.update();
    assert_eq!(install.leg_modes(), modes([("Asked about", "undecided")]));
}

#[test]
fn an_order_that_never_filled_does_not_put_its_leg_in_doubt() {
    let install = Install::new();
    install.leg("One rejected");
    install.tag("One rejected", BROKER_ID);
    install.tag_of("One rejected", NOREN_ID, 0.0);
    install.update();
    assert_eq!(install.leg_modes(), modes([("One rejected", "live")]));
}

/// The columns 1.0.15 has, in each table.
const OLD: [(&str, &str); 3] = [
    (
        "strategy_order_tags",
        "id, orderid, user_id, strategy, symbol, exchange, product, applied_quantity, \
         applied_notional, created_at",
    ),
    (
        "strategy_pending_fills",
        "id, orderid, filled_quantity, average_price, action, created_at",
    ),
    (
        "strategy_positions",
        "id, user_id, strategy, symbol, exchange, product, quantity, average_price, \
         realized_pnl, today_realized_pnl, trade_date, updated_at",
    ),
];

/// A trader with years of trades: 30 days of 5,000 orders, and every leg they
/// ever had.
#[test]
fn a_large_book_is_migrated_once_and_keeps_every_id_and_figure() {
    let install = Install::new();
    let fill = |sql: &str| install.kit.db.conn().unwrap().execute_batch(sql).unwrap();
    fill(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 150000)
         INSERT INTO strategy_order_tags (id, orderid, user_id, strategy, symbol, exchange,
             product, applied_quantity, applied_notional, created_at)
             SELECT i * 2, 'order ' || i, 'trader', 'S' || (i % 40), 'SYM' || (i % 500), 'NSE', 'MIS',
                 i % 7, (i % 7) * 100.25, '2026-12-01 04:00:00.000000' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
         INSERT INTO strategy_positions (id, user_id, strategy, symbol, exchange, product,
             quantity, average_price, realized_pnl, today_realized_pnl, trade_date, updated_at)
             SELECT i * 3, 'trader', 'S' || (i % 40), 'SYM' || i, 'NSE', 'MIS', i % 11 - 5, i / 7.0,
                 i / 3.0, i / 9.0, '2026-12-01', '2026-12-01 04:00:00.000000' FROM n;
         INSERT INTO strategy_pending_fills (orderid, filled_quantity, average_price, action,
             created_at) VALUES ('late', 5, 101.5, 'BUY', '2026-12-01 04:00:00.000000');",
    );
    let before = OLD.map(|(table, columns)| install.rows(table, columns));
    install.migrate();
    for ((table, columns), rows) in OLD.iter().zip(&before) {
        assert!(rows == &install.rows(table, columns), "{table} changed");
        let undecided = install.rows(table, "mode");
        assert!(undecided.iter().all(|mode| mode == "[\"undecided\"]"));
    }
    let schema = || install.rows("sqlite_master AS m, (SELECT 0 AS id)", "m.name, m.sql");
    let migrated = schema();
    // The next start of the app changes nothing.
    install.migrate();
    assert!(migrated == schema());
    let intact: String = install
        .kit
        .db
        .conn()
        .unwrap()
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(intact, "ok");
}

#[test]
fn ids_and_figures_are_kept_by_the_sorting() {
    let install = Install::new();
    install.leg_of("Live only", -7.5, 431.25, 1234.5);
    install.tag("Live only", BROKER_ID);
    let before = OLD.map(|(table, columns)| install.rows(table, columns));
    install.update();
    for ((table, columns), rows) in OLD.iter().zip(&before) {
        assert_eq!(rows, &install.rows(table, columns), "{table}");
    }
    assert_eq!(install.leg_modes(), modes([("Live only", "live")]));
}

#[test]
fn a_second_start_sorts_nothing_again() {
    let install = Install::new();
    install.leg("Unknown");
    install.update();
    install.logged_live("Unknown", BROKER_ID, "placeorder");
    install.sort();
    assert_eq!(install.leg_modes(), modes([("Unknown", "undecided")]));
}

/// No trace of the sandbox proves nothing then, so nothing is called Live, and
/// the next start decides.
#[test]
fn a_sandbox_that_cannot_be_read_leaves_every_leg_undecided_until_it_can() {
    let install = Install::new();
    install.leg("Live only");
    install.tag("Live only", BROKER_ID);
    install.migrate();
    let broken = SandboxDb::open_in_memory().unwrap();
    broken
        .with_conn(|conn| conn.execute_batch("DROP TABLE sandbox_orders"))
        .unwrap();
    let sorted = install.kit.book.sort_undecided(&install.logs, &broken);
    assert!(sorted.is_err());
    assert_eq!(install.leg_modes(), modes([("Live only", "undecided")]));

    install.sort();
    assert_eq!(install.leg_modes(), modes([("Live only", "live")]));
}

/// What the strategies read must not change by an update: the exit of a held
/// position would stop firing.
#[test]
fn an_undecided_leg_goes_on_in_each_mode_with_that_modes_trades() {
    let install = Install::new();
    install.leg_of("Both", 100.0, 500.0, 50.0);
    install.update();
    let kit = &install.kit;
    kit.tag(LIVE, "7", "Both", "CNC");
    kit.fill(LIVE, "7", -100.0, 510.0, true);
    assert_eq!(kit.leg(SANDBOX, "Both"), (100.0, 500.0, 50.0));
    let (live, undecided) = kit.book.counted_legs(LIVE, Some("Both")).unwrap();
    assert_eq!(undecided, 1);
    let carried = &live[0];
    assert_eq!((carried.quantity, carried.realized_pnl), (0.0, 1050.0));
    assert_eq!(carried.today_realized_pnl, 1000.0);
}

#[test]
fn an_answer_gives_the_leg_to_one_mode_and_the_other_keeps_its_own_trades() {
    let install = Install::new();
    install.leg_of("Both", 100.0, 500.0, 0.0);
    install.update();
    let kit = &install.kit;
    kit.tag(SANDBOX, "7", "Both", "CNC");
    kit.fill(SANDBOX, "7", 10.0, 400.0, true);
    assert_eq!(kit.book.settle_undecided("Both", LIVE).unwrap(), 1);
    assert_eq!(kit.leg(LIVE, "Both"), (100.0, 500.0, 0.0));
    assert_eq!(kit.leg(SANDBOX, "Both"), (10.0, 400.0, 0.0));
    assert_eq!(kit.book.settle_undecided("Both", LIVE).unwrap(), 0);
}

/// The desktop has no command for them, so the page asks about a closed leg
/// too, as long as its profit or loss counts somewhere.
#[test]
fn a_closed_leg_with_a_result_is_asked_about_and_an_empty_one_is_not() {
    let install = Install::new();
    install.leg_of("Closed", 0.0, 0.0, 250.0);
    install.leg_of("Never held", 0.0, 0.0, 0.0);
    install.update();
    let book = install.kit.book.open_book(LIVE).unwrap();
    let asked: Vec<&str> = book
        .undecided_legs
        .iter()
        .map(|leg| leg.strategy.as_str())
        .collect();
    assert_eq!(asked, ["Closed"]);
}

/// A leg and an order can be there once in each mode.
#[test]
fn a_leg_can_exist_once_in_each_mode_afterwards() {
    let install = Install::new();
    install.leg("Live only");
    install.tag("Live only", BROKER_ID);
    install.update();
    let copy = "INSERT INTO strategy_positions (user_id, strategy, symbol, exchange, product, \
         mode, updated_at) SELECT user_id, strategy, symbol, exchange, product, 'sandbox', \
         updated_at FROM strategy_positions WHERE mode = 'live'";
    install.run(copy, []);
    let conn = install.kit.db.conn().unwrap();
    assert!(conn.execute(copy, []).is_err());
    drop(conn);
    assert!(install.dir.path().exists());
}
