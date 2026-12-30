//! The web's strategy book and its Positions answers, call by call.
//!
//! `tests/fixtures/strategy_book/*.jsonl` (its README tells how they were
//! recorded) hold what OpenAlgo web did: every call its own tests made, and
//! random order histories. The desktop must give the same answers and leave
//! the same rows.

use super::super::pages::symbols_of_pages;
use super::super::settle::Settlement;
use super::super::{shares_of, Held, StrategyPositions};
use crate::brokers::types::{ExactRow, Order};
use crate::clock::ManualClock;
use crate::db::sqlite::SqliteDb;
use crate::events::ClosingOrder;
use crate::services::strategy_names::{Holder, SavedNames, PAGE_NAMES};
use crate::strategy::book::{BookClose, BookFill, BookOrder, OpenBook, StrategyBook};
use crate::strategy::RunMode;
use crate::trading::names::is_deployment_id;
use chrono::{DateTime, Utc};
use indexmap::IndexSet;
use rusqlite::types::Value as Cell;
use rust_decimal::prelude::FromPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// The columns the fixture keeps of each table, in its order.
const TABLES: [(&str, &str, &str); 4] = [
    (
        "tags",
        "strategy_order_tags",
        "orderid, mode, user_id, strategy, symbol, exchange, product, closes_position, \
         legs_at_close, applied_quantity, applied_notional, created_at",
    ),
    (
        "legs",
        "strategy_positions",
        "id, user_id, strategy, symbol, exchange, product, mode, quantity, average_price, \
         realized_pnl, today_realized_pnl, trade_date, traded_on, session_start_quantity, \
         updated_at",
    ),
    (
        "carried",
        "strategy_carried_legs",
        "leg_id, mode, quantity, average_price, realized_pnl, today_realized_pnl, trade_date, \
         traded_on, session_start_quantity",
    ),
    (
        "pending",
        "strategy_pending_fills",
        "orderid, mode, filled_quantity, average_price, action, completes_order",
    ),
];

/// Columns of our own that the fixture does not carry and a row must have.
fn also_needed(table: &str) -> &'static str {
    match table {
        "strategy_carried_legs" => ", updated_at",
        "strategy_pending_fills" => ", created_at",
        _ => "",
    }
}

struct Replay {
    db: Arc<SqliteDb>,
    book: StrategyBook,
    at: DateTime<Utc>,
    _dir: tempfile::TempDir,
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// A number, also one that the web's stand-in for a broker wrote as text.
fn number(v: &Value) -> f64 {
    let written = || v.as_str().and_then(|text| text.parse().ok());
    v.as_f64().or_else(written).unwrap_or_default()
}

fn mode_of(step: &Value) -> RunMode {
    RunMode::parse(text(&step["mode"])).unwrap()
}

impl Replay {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(SqliteDb::new(&dir.path().join("openalgo.db")).unwrap());
        let at = DateTime::UNIX_EPOCH;
        let book = StrategyBook::new(db.clone(), ManualClock::new(at), (3, 0));
        Self {
            db,
            book,
            at,
            _dir: dir,
        }
    }

    /// The book at the step's moment, with its session expiry.
    fn go_to(&mut self, step: &Value) {
        let at = DateTime::parse_from_rfc3339(text(&step["at"])).unwrap();
        self.at = at.with_timezone(&Utc);
        let expiry = step["expiry"].as_str().unwrap_or("03:00");
        let (hour, minute) = expiry.split_once(':').unwrap();
        let expiry = (hour.parse().unwrap(), minute.parse().unwrap());
        self.book = StrategyBook::new(self.db.clone(), ManualClock::new(self.at), expiry);
    }

    fn write_table(&self, (name, table, columns): (&str, &str, &str), rows: &Value) {
        let conn = self.db.conn().unwrap();
        conn.execute(&format!("DELETE FROM {table}"), []).unwrap();
        let more = also_needed(table);
        for row in rows.as_array().into_iter().flatten() {
            let mut cells: Vec<Cell> = row.as_array().unwrap().iter().map(cell).collect();
            if !more.is_empty() {
                cells.push(Cell::Text(crate::strategy::store::ts(self.at)));
            }
            let marks = vec!["?"; cells.len()].join(", ");
            conn.execute(
                &format!("INSERT INTO {table} ({columns}{more}) VALUES ({marks})"),
                rusqlite::params_from_iter(cells),
            )
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    fn table(&self, (name, table, columns): (&str, &str, &str)) -> Value {
        let conn = self.db.conn().unwrap();
        let order = if name == "carried" {
            "leg_id, mode"
        } else {
            "id"
        };
        let mut read = conn
            .prepare(&format!("SELECT {columns} FROM {table} ORDER BY {order}"))
            .unwrap();
        let width = read.column_count();
        let rows = read
            .query_map([], |r| {
                let cells: rusqlite::Result<Vec<Value>> =
                    (0..width).map(|i| Ok(json_of(r.get(i)?))).collect();
                Ok(Value::Array(cells?))
            })
            .unwrap();
        Value::Array(rows.collect::<rusqlite::Result<_>>().unwrap())
    }

    /// Do what the step did, and answer what it asked for.
    fn run(&self, step: &Value) -> Option<Value> {
        let part = |i: usize| text(&step["contract"][i]);
        let orderid = text(&step["orderid"]);
        let strategy = text(&step["strategy"]);
        match text(&step["do"]) {
            // An order of a version that kept no mode.
            "tag" if step["mode"] == "undecided" => {
                let stamp = crate::strategy::store::ts(self.at);
                let conn = self.db.conn().unwrap();
                conn.execute(
                    "INSERT INTO strategy_order_tags (orderid, user_id, strategy, symbol, \
                     exchange, product, mode, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'undecided', ?7)",
                    rusqlite::params![
                        orderid,
                        text(&step["user"]),
                        strategy,
                        part(0),
                        part(1),
                        part(2),
                        stamp
                    ],
                )
                .unwrap();
                None
            }
            "tag" => {
                let order = BookOrder {
                    orderid,
                    mode: mode_of(step),
                    user_id: text(&step["user"]),
                    strategy,
                    symbol: part(0),
                    exchange: part(1),
                    product: part(2),
                };
                self.book.record_order(&order).unwrap();
                None
            }
            "close" => {
                let orders = [ClosingOrder {
                    orderid: orderid.into(),
                    quantity: 0.0,
                }];
                let close = BookClose {
                    mode: mode_of(step),
                    placed_by: strategy,
                    symbol: part(0),
                    exchange: part(1),
                    product: part(2),
                    orders: &orders,
                };
                self.book.record_close(&close).unwrap();
                None
            }
            "fill" => {
                let fill = BookFill {
                    orderid,
                    mode: mode_of(step),
                    filled_quantity: number(&step["quantity"]),
                    average_price: number(&step["price"]),
                    action: text(&step["action"]),
                    completes_order: step["completes"] == true,
                };
                self.book.apply_fill(&fill).unwrap();
                None
            }
            "clear" => {
                let deleted = step["orders_deleted"] == true;
                self.book.clear_sandbox(deleted).unwrap();
                None
            }
            "settle" => {
                let settled = self.book.settle_undecided(strategy, mode_of(step));
                Some(json!(settled.unwrap()))
            }
            "counted" => {
                let strategy = step["strategy"].as_str();
                Some(json!(self
                    .book
                    .counted_legs(mode_of(step), strategy)
                    .unwrap()))
            }
            "own" => {
                let mut legs = self.book.own_legs(mode_of(step));
                if let Some(wanted) = step["strategy"].as_str() {
                    legs.retain(|leg| leg.strategy == wanted);
                }
                Some(json!(legs))
            }
            "held" => Some(json!(self.held(step))),
            other => panic!("{other} is not a step"),
        }
    }

    fn held(&self, step: &Value) -> StrategyPositions {
        let mode = mode_of(step);
        let mut book = self.book.open_book(mode).unwrap();
        // The web asks about open legs only: it has a command for the others.
        book.undecided_legs.retain(|leg| leg.quantity != 0.0);
        let mut shares = shares_of(&book);
        let mut unconfirmed: IndexSet<Holder> =
            book.unknown_legs.iter().map(Holder::of_leg).collect();
        let broker = &step["broker"];
        if mode == RunMode::Live && !book.unfilled_orders.is_empty() && broker["feed"] != true {
            let settlement = settlement(&book, broker);
            let positions = positions(broker);
            let asked = settlement.needs_positions();
            assert_eq!(asked, broker.get("positions").is_some(), "positions asked");
            unconfirmed.extend(settlement.settle(&mut shares, positions.as_ref()));
        }
        let pages = PAGE_NAMES.map(|(tag, _)| tag);
        let filled = self
            .book
            .filled_orders(mode, &pages, &symbols_of_pages(&book));
        let held = Held {
            mode,
            book: &book,
            shares,
            unconfirmed,
            filled: &filled.unwrap(),
        };
        held.answer(&SavedNames::new())
    }
}

fn settlement<'a>(book: &'a OpenBook, broker: &Value) -> Settlement<'a> {
    let rows = broker["orders"].as_array().cloned().unwrap_or_default();
    let rows: Vec<ExactRow<Order>> = rows.iter().map(order_row).collect();
    Settlement::new(&book.unfilled_orders, &rows)
}

fn positions(broker: &Value) -> Option<HashMap<(String, String, String), f64>> {
    let rows = broker["positions"].as_array()?;
    let key = |r: &Value, i: usize| text(&r[i]).to_string();
    let held = rows.iter().map(|r| {
        let position = (key(r, 0), key(r, 1), key(r, 2));
        (position, number(&r[3]))
    });
    Some(held.collect())
}

fn order_row(o: &Value) -> ExactRow<Order> {
    let exact = |v: &Value| Decimal::from_f64(number(v)).unwrap();
    ExactRow {
        quantity: exact(&o["quantity"]),
        filled: o.get("filled_quantity").map(exact),
        row: Order {
            order_id: text(&o["orderid"]).into(),
            exchange_order_id: None,
            symbol: text(&o["symbol"]).into(),
            exchange: text(&o["exchange"]).into(),
            side: text(&o["action"]).into(),
            quantity: number(&o["quantity"]) as i32,
            filled_quantity: 0,
            pending_quantity: 0,
            price: 0.0,
            trigger_price: 0.0,
            average_price: number(&o["average_price"]),
            order_type: "MARKET".into(),
            product: text(&o["product"]).into(),
            status: text(&o["order_status"]).into(),
            validity: "DAY".into(),
            order_timestamp: String::new(),
            exchange_timestamp: None,
            rejection_reason: None,
            order_tag: None,
            reported_filled_quantity: None,
        },
    }
}

fn cell(v: &Value) -> Cell {
    match v {
        Value::Null => Cell::Null,
        Value::Bool(b) => Cell::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map_or(Cell::Real(number(v)), Cell::Integer),
        Value::String(s) => Cell::Text(s.clone()),
        other => Cell::Text(other.to_string()),
    }
}

fn json_of(cell: Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Integer(i) => json!(i),
        Cell::Real(f) => json!(f),
        Cell::Text(s) if s.starts_with('{') => serde_json::from_str(&s).unwrap(),
        Cell::Text(s) => json!(s),
        Cell::Blob(_) => panic!("the book stores no blob"),
    }
}

/// Where two answers differ. A figure may differ by what a sum of binary
/// fractions does; a time is compared by its presence, because each of the
/// web's was a few microseconds later.
fn differ(ours: &Value, web: &Value, at: &str, found: &mut Vec<String>) {
    match (ours, web) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                differ(a, b, &format!("{at}[{i}]"), found);
            }
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, web) in b {
                let ours = a.get(key).unwrap_or(&Value::Null);
                differ(ours, web, &format!("{at}.{key}"), found);
            }
        }
        (Value::Bool(b), Value::Number(n)) | (Value::Number(n), Value::Bool(b))
            if n.as_i64() == Some(i64::from(*b)) => {}
        (Value::Number(_), Value::Number(_)) => {
            let (a, b) = (number(ours), number(web));
            if (a - b).abs() > 1e-9 * b.abs().max(1.0) {
                found.push(format!("{at}: {a} and the web's {b}"));
            }
        }
        (Value::String(a), Value::String(b)) if is_time(a) && is_time(b) => {}
        _ if ours == web => {}
        _ => found.push(format!("{at}: {ours} and the web's {web}")),
    }
}

fn is_time(text: &str) -> bool {
    text.len() > 18 && text.starts_with("20") && text.as_bytes()[13] == b':'
}

/// An OpenScript run and an Agent routine have a name of their own, and a
/// history here has neither store.
fn without_saved_names(mut held: Value) -> Value {
    for list in ["legs", "undecided"] {
        let legs = held.get_mut(list).and_then(Value::as_array_mut);
        for leg in legs.into_iter().flatten() {
            let strategy = text(&leg["strategy"]);
            if is_deployment_id(strategy) || strategy.starts_with("OpenAlgo Routine ") {
                leg["name"] = Value::Null;
            }
        }
    }
    held
}

fn replay(replay: &mut Replay, history: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for table in TABLES {
        replay.write_table(table, &json!([]));
    }
    for (n, step) in history["steps"].as_array().unwrap().iter().enumerate() {
        replay.go_to(step);
        for table in TABLES {
            if let Some(rows) = step["set"].get(table.0) {
                replay.write_table(table, rows);
            }
        }
        // The page's answer covers the book's: it is read from it.
        if step["do"] == "open" {
            continue;
        }
        if let Some(ours) = replay.run(step) {
            let at = format!("step {n} {}", text(&step["do"]));
            differ(
                &without_saved_names(ours),
                &without_saved_names(step["gives"].clone()),
                &at,
                &mut found,
            );
        }
    }
    for table in TABLES {
        let ours = replay.table(table);
        let mut web = history["ends"][table.0].clone();
        if table.0 == "tags" {
            without_closers(&ours, &mut web);
        }
        differ(&ours, &web, table.0, &mut found);
    }
    found
}

/// Here an order that closes a position is kept without an owner: it ends
/// the legs of everybody who holds the contract.
fn without_closers(ours: &Value, web: &mut Value) {
    const OWNER: usize = 2;
    let ours = ours.as_array().into_iter().flatten();
    for (ours, web) in ours.zip(web.as_array_mut().into_iter().flatten()) {
        if ours[OWNER] == "" {
            web[OWNER] = json!("");
        }
    }
}

fn replay_all(file: &Path) {
    let mut book = Replay::new();
    let text = std::fs::read_to_string(file).unwrap();
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in text.lines() {
        let history: Value = serde_json::from_str(line).unwrap();
        let found = replay(&mut book, &history);
        count += 1;
        if !found.is_empty() {
            let shown = found.iter().take(3).cloned().collect::<Vec<_>>();
            wrong.push(format!("{}\n    {}", history["name"], shown.join("\n    ")));
        }
    }
    assert!(count > 0, "no histories in {}", file.display());
    assert!(
        wrong.is_empty(),
        "{} of {count} histories differ:\n{}",
        wrong.len(),
        wrong
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/strategy_book")
        .join(name)
}

#[test]
fn every_call_of_the_webs_own_tests_answers_the_same() {
    replay_all(&fixture("web_tests.jsonl"));
}

#[test]
fn random_order_histories_give_the_webs_figures() {
    replay_all(&fixture("histories.jsonl"));
}
