//! One deployment's orders, fills and positions (web
//! `services/openscript_books.py`).
//!
//! Read from the platform's own global book on the side the run traded on,
//! then narrowed to this deployment: for money the destination is the
//! authority, and this deployment's own order rows only decide which of its
//! rows belong here (matched by order id, or by the `strategy` tag where the
//! book carries it). The envelope comes back in the shape it arrived in so
//! the page renders it with the same table; only aggregates are recounted.
//!
//! Positions are weaker and say so: a position row is per contract and may
//! hold size somebody else opened. The profit beside them is this
//! deployment's own, worked out from its own fills, never the account's.

use super::services::RunnerServices;
use super::store::{holdings, Holding, OrderRow};
use crate::brokers::common::mapping::same_product;
use crate::services::held_book::{at_least, for_a_page};
use crate::services::tools_service::CRYPTO;
use crate::strategy::dispatch::{Book, RunMode};
use serde_json::{json, Value};
use std::collections::HashSet;

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    }
}

const ROW_KEYS: &[&str] = &["orders", "trades", "positions", "positionbook", "data"];

/// The rows a book answered and the key they were under (`None`: a bare list).
fn rows_and_shape(data: &Value, key: &str) -> (Vec<Value>, Option<String>) {
    let rows = |v: &Value| -> Vec<Value> {
        v.as_array()
            .map(|a| a.iter().filter(|r| r.is_object()).cloned().collect())
            .unwrap_or_default()
    };
    if data.is_array() {
        return (rows(data), None);
    }
    if let Some(m) = data.as_object() {
        for k in std::iter::once(key).chain(ROW_KEYS.iter().copied()) {
            if let Some(v) = m.get(k).filter(|v| v.is_array()) {
                return (rows(v), Some(k.to_string()));
            }
        }
    }
    (Vec::new(), None)
}

fn narrowed(payload: &mut Value, data: &Value, kept: Vec<Value>, under: Option<String>) {
    let new_data = match under {
        None => Value::Array(kept),
        Some(k) => {
            let mut m = data.as_object().cloned().unwrap_or_default();
            m.insert(k, Value::Array(kept));
            Value::Object(m)
        }
    };
    if let Some(p) = payload.as_object_mut() {
        p.insert("data".into(), new_data);
        p.entry("status").or_insert(json!("success"));
    }
}

fn as_error(response: Value, fallback: &str) -> Value {
    let m = text(&response["message"]);
    json!({"status": "error", "message": if m.is_empty() { fallback.to_string() } else { m }})
}

fn mine(rows: Vec<Value>, tag: &str, ids: &HashSet<String>) -> Vec<Value> {
    rows.into_iter()
        .filter(|r| {
            let id = text(&r["orderid"]);
            (!id.is_empty() && ids.contains(&id))
                || (!tag.is_empty() && text(&r["strategy"]) == tag)
        })
        .collect()
}

/// What the books need of a deployment's own orders, worked out where the
/// orders were read (the blocking pool): a ledger grows with every order
/// the deployment ever placed, and the async workers carry the feed.
#[derive(Debug, Default)]
pub struct OwnBook {
    /// Its order ids.
    ids: HashSet<String>,
    /// The contracts it traded.
    traded: HashSet<(String, String)>,
    /// What it holds, from its own fills.
    held: Vec<Holding>,
}

impl OwnBook {
    pub fn of(own: &[OrderRow]) -> OwnBook {
        OwnBook {
            ids: own
                .iter()
                .filter_map(|o| o.orderid.clone())
                .filter(|s| !s.is_empty())
                .collect(),
            traded: own
                .iter()
                .filter(|o| o.filled_quantity > 0 || o.orderid.is_some())
                .map(|o| (o.symbol.clone(), o.exchange.clone()))
                .collect(),
            held: holdings(own),
        }
    }
}

/// This deployment's orders, in the global orderbook's envelope.
pub async fn orderbook(
    services: &dyn RunnerServices,
    tag: &str,
    mode: RunMode,
    own: &OwnBook,
) -> Value {
    let mut payload = match services.book(mode, Book::Orders).await {
        Ok(p) => p,
        Err(e) => return as_error(e, "Could not read the orderbook"),
    };
    let data = payload["data"].clone();
    let (found, under) = rows_and_shape(&data, "orders");
    let orders = mine(found, tag, &own.ids);
    let stats = crate::strategy::views::statistics(&orders, &data["statistics"]);
    narrowed(&mut payload, &data, orders, under);
    if let Some(d) = payload["data"].as_object_mut() {
        if d.contains_key("statistics") {
            d.insert("statistics".into(), stats);
        }
    }
    payload
}

/// This deployment's fills.
pub async fn tradebook(
    services: &dyn RunnerServices,
    tag: &str,
    mode: RunMode,
    own: &OwnBook,
) -> Value {
    let mut payload = match services.book(mode, Book::Trades).await {
        Ok(p) => p,
        Err(e) => return as_error(e, "Could not read the tradebook"),
    };
    let data = payload["data"].clone();
    let (found, under) = rows_and_shape(&data, "trades");
    let kept = mine(found, tag, &own.ids);
    narrowed(&mut payload, &data, kept, under);
    payload
}

const ACCOUNT_TOTALS: &[&str] = &[
    "total_pnl",
    "total_pnl_today",
    "total_unrealized_pnl",
    "total_today_realized_pnl",
    "total_realized_pnl",
];

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The contracts this deployment traded, with its own profit as the totals.
pub async fn positions(services: &dyn RunnerServices, mode: RunMode, own: &OwnBook) -> Value {
    let traded = &own.traded;
    let mut payload = match services.book(mode, Book::Positions).await {
        Ok(p) => for_a_page(p),
        Err(e) => return as_error(e, "Could not read the positions"),
    };
    let data = payload["data"].clone();
    let (found, under) = rows_and_shape(&data, "positions");
    let kept: Vec<Value> = found
        .into_iter()
        .filter(|r| traded.contains(&(text(&r["symbol"]), text(&r["exchange"]))))
        .collect();
    let held = &own.held;
    let realized: f64 = held.iter().map(|h| h.realized).sum();
    let unrealized: f64 = held
        .iter()
        .filter(|h| h.quantity != 0)
        .filter_map(|h| {
            let avg = h.average_price?;
            let ltp = kept
                .iter()
                .find(|r| text(&r["symbol"]) == h.symbol && text(&r["exchange"]) == h.exchange)
                .and_then(|r| crate::risk::value_to_f64(&r["ltp"]))?;
            Some((ltp - avg) * h.quantity as f64)
        })
        .sum();
    narrowed(&mut payload, &data, kept, under);
    if let Some(p) = payload.as_object_mut() {
        for k in ACCOUNT_TOTALS {
            p.remove(*k);
        }
        p.insert("total_pnl".into(), json!(round2(realized + unrealized)));
        p.insert(
            "total_pnl_today".into(),
            json!(round2(realized + unrealized)),
        );
        p.insert("total_unrealized_pnl".into(), json!(round2(unrealized)));
        p.insert("total_today_realized_pnl".into(), json!(round2(realized)));
        p.insert("total_realized_pnl".into(), json!(round2(realized)));
    }
    payload
}

fn same_equity(a: &str, b: &str) -> bool {
    a == b || (matches!(a, "NSE" | "BSE") && matches!(b, "NSE" | "BSE"))
}

/// The list of rows a book answered, or `None` when it answered none.
fn row_list(data: &Value, key: &str) -> Option<Vec<Value>> {
    let list = if data.is_array() {
        data
    } else {
        data.get(key).filter(|v| v.is_array())?
    };
    Some(
        list.as_array()?
            .iter()
            .filter(|r| r.is_object())
            .cloned()
            .collect(),
    )
}

/// Adds one book's rows for a contract to `net`. `None` when the book has no
/// list of rows or a matching row's quantity is not a number; otherwise
/// whether any row matched.
fn add_rows(
    data: &Value,
    key: &str,
    matches: impl Fn(&Value) -> bool,
    net: &mut f64,
) -> Option<bool> {
    let mut seen = false;
    for r in row_list(data, key)?.iter().filter(|r| matches(r)) {
        *net += crate::risk::value_to_f64(&r["quantity"]).filter(|q| q.is_finite())?;
        seen = true;
    }
    Some(seen)
}

/// How a destination's position book names a contract the run holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// The symbols its row may carry.
    pub symbols: Vec<String>,
    pub exchange: String,
    /// `None` where the book cannot tell which product an order named.
    pub product: Option<String>,
}

impl Listed {
    /// A crypto broker keeps no product: its adapter reports every
    /// derivative as NRML and every coin as CNC, whatever the order said
    /// (MIS, where a deployment saved none), so a Live crypto position is
    /// told by its contract alone. Sandbox keeps the product it was sent. A
    /// broker with one product for F&O lists an MIS holding as NRML
    /// (`RunnerServices::book_product`).
    pub fn of(services: &dyn RunnerServices, mode: RunMode, held: &Holding) -> Self {
        let exchange = held.exchange.clone();
        if mode == RunMode::Live && exchange == CRYPTO {
            return Self {
                symbols: services.coin_markets(&held.symbol, &exchange),
                exchange,
                product: None,
            };
        }
        let product = services.book_product(mode, &exchange, &held.product);
        Self {
            symbols: vec![held.symbol.clone()],
            exchange,
            product: Some(product),
        }
    }

    /// Whether `row` of a position book is this contract's.
    fn is(&self, row: &Value) -> bool {
        let product = self.product.as_ref();
        self.symbols.contains(&text(&row["symbol"]))
            && text(&row["exchange"]) == self.exchange
            && product.is_none_or(|p| same_product(&self.exchange, &text(&row["product"]), p))
    }
}

/// What the destination itself holds in one contract, signed: its position
/// rows for the contract, plus, for delivery (`CNC`), the shares already
/// settled into its holdings (T+1 moves a delivery position there, and
/// selling from holdings is how it is closed). A Stop caps its exit with
/// this, so it never sells what the account does not hold.
///
/// **Unknown is not flat.** `None` when the books do not say: no row for the
/// contract at all (a book that has not caught up with a fill yet, or one cut
/// short), a payload with no list of rows, a quantity that is not a number,
/// or less than one whole unit (part of a coin), which is neither flat nor
/// something a run can close. Only a row the destination answered for this
/// contract, quantity zero included, says it is flat.
pub fn destination_net(
    positions: &Value,
    holdings: Option<&Value>,
    contract: &Listed,
) -> Option<i64> {
    let exchange = contract.exchange.as_str();
    let listed = |r: &Value| contract.symbols.contains(&text(&r["symbol"]));
    let mut net = 0.0;
    let mut seen = add_rows(
        &positions["data"],
        "positions",
        |r| contract.is(r),
        &mut net,
    )?;
    if contract
        .product
        .as_ref()
        .is_some_and(|p| p.eq_ignore_ascii_case("CNC"))
    {
        if let Some(h) = holdings {
            seen |= add_rows(
                &h["data"],
                "holdings",
                |r| listed(r) && same_equity(&text(&r["exchange"]), exchange),
                &mut net,
            )?;
        }
    }
    // Toward zero: this only ever caps an exit, so reading less than is
    // there errs on the side of closing less.
    let whole = net.trunc() as i64;
    (seen && (net == 0.0 || whole != 0)).then_some(whole)
}

/// Whether `net`, what the position book says of the contract, settles an
/// exit of `own`. A broker with two position lists that differ says how much
/// is held at least (`held_book`): enough up to that size. A Stop that sent
/// only that part of a larger position would call the rest closed.
pub fn settles(positions: &Value, contract: &Listed, net: i64, own: i64) -> bool {
    let rows = row_list(&positions["data"], "positions").unwrap_or_default();
    let more = rows.iter().any(|r| at_least(r) && contract.is(r));
    !more || net.unsigned_abs() >= own.unsigned_abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(symbol: &str, exchange: &str, product: &str) -> Listed {
        Listed {
            symbols: vec![symbol.into()],
            exchange: exchange.into(),
            product: Some(product.into()),
        }
    }

    /// A crypto broker's row says NRML or CNC whatever the order said, and a
    /// coin bought for USDT is the row of its INR market.
    #[test]
    fn a_crypto_position_is_told_by_its_contract() {
        let positions = json!({"status": "success", "data": [
            {"symbol": "BTCUSDFUT", "exchange": "CRYPTO", "product": "NRML", "quantity": -3},
            {"symbol": "DOGEINR", "exchange": "CRYPTO", "product": "CNC", "quantity": 99.9},
            {"symbol": "ETHINR", "exchange": "CRYPTO", "product": "CNC", "quantity": 0.998}
        ]});
        let net = |symbols: &[&str]| {
            let contract = Listed {
                symbols: symbols.iter().map(|s| s.to_string()).collect(),
                exchange: "CRYPTO".into(),
                product: None,
            };
            destination_net(&positions, None, &contract)
        };
        assert_eq!(net(&["BTCUSDFUT"]), Some(-3));
        assert_eq!(net(&["DOGEUSDT", "DOGEINR"]), Some(99));
        // Part of a coin is not flat, and the run cannot close it.
        assert_eq!(net(&["ETHINR"]), None);
        assert_eq!(net(&["SOLUSDFUT"]), None, "not listed is unknown");
        // Sandbox keeps the product each order named.
        assert_eq!(
            destination_net(&positions, None, &told("BTCUSDFUT", "CRYPTO", "MIS")),
            None
        );
    }

    #[test]
    fn the_destination_net_is_read_per_contract() {
        let positions = json!({"status": "success", "data": [
            {"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "quantity": 7},
            {"symbol": "SBIN", "exchange": "NSE", "product": "CNC", "quantity": "-2"},
            {"symbol": "SBIN", "exchange": "BSE", "product": "MIS", "quantity": 50},
            {"symbol": "INFY", "exchange": "NSE", "product": "MIS", "quantity": 9},
            {"symbol": "TCS", "exchange": "NSE", "product": "MIS", "quantity": 0}
        ]});
        let holdings = json!({"status": "success", "data": {"holdings": [
            {"symbol": "SBIN", "exchange": "BSE", "product": "CNC", "quantity": 10},
            {"symbol": "INFY", "exchange": "NSE", "product": "CNC", "quantity": 4}
        ], "statistics": {}}});
        assert_eq!(
            destination_net(&positions, Some(&holdings), &told("SBIN", "NSE", "MIS")),
            Some(7)
        );
        // Delivery adds settled shares, on either equity exchange.
        assert_eq!(
            destination_net(&positions, Some(&holdings), &told("SBIN", "NSE", "CNC")),
            Some(8)
        );
        assert_eq!(
            destination_net(&positions, None, &told("SBIN", "NSE", "CNC")),
            Some(-2)
        );
        // A row answered with zero is flat.
        assert_eq!(
            destination_net(&positions, None, &told("TCS", "NSE", "MIS")),
            Some(0)
        );
        // A delivery position already settled: holdings alone say what is held.
        assert_eq!(
            destination_net(&positions, Some(&holdings), &told("INFY", "BSE", "CNC")),
            Some(4)
        );
    }

    /// Nubra shows a position that was bought as NRML as CNC. An intraday one
    /// is another position, and delivered shares are another one than a
    /// carried derivative.
    #[test]
    fn a_carried_derivative_is_found_under_the_brokers_word() {
        let positions = json!({"status": "success", "data": [
            {"symbol": "NIFTY27OCT26FUT", "exchange": "NFO", "product": "CNC", "quantity": 65},
            {"symbol": "SBIN", "exchange": "NSE", "product": "CNC", "quantity": 5}
        ]});
        let net = |contract: &Listed| destination_net(&positions, None, contract);
        assert_eq!(net(&told("NIFTY27OCT26FUT", "NFO", "NRML")), Some(65));
        assert_eq!(net(&told("NIFTY27OCT26FUT", "NFO", "MIS")), None);
        assert_eq!(net(&told("SBIN", "NSE", "NRML")), None);
    }

    /// LOG-04b: a book that does not mention the contract, answers no rows,
    /// or answers a quantity that is not a number, is unknown, never flat.
    #[test]
    fn a_book_that_does_not_say_is_not_flat() {
        let positions = json!({"status": "success", "data": [
            {"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "quantity": "n/a"}
        ]});
        assert_eq!(
            destination_net(&positions, None, &told("SBIN", "NSE", "MIS")),
            None
        );
        assert_eq!(
            destination_net(&positions, None, &told("WIPRO", "NSE", "MIS")),
            None
        );
        let empty = json!({"status": "success", "data": []});
        assert_eq!(
            destination_net(&empty, None, &told("SBIN", "NSE", "MIS")),
            None
        );
        assert_eq!(
            destination_net(&json!({}), None, &told("SBIN", "NSE", "MIS")),
            None
        );
        let no_list = json!({"status": "success", "data": {"note": "busy"}});
        assert_eq!(
            destination_net(&no_list, None, &told("SBIN", "NSE", "MIS")),
            None
        );
        // Holdings that cannot be read leave a delivery position unknown.
        assert_eq!(
            destination_net(
                &empty,
                Some(&json!({"data": null})),
                &told("SBIN", "NSE", "CNC")
            ),
            None
        );
    }

    #[test]
    fn shapes_are_kept() {
        let (rows, under) = rows_and_shape(&json!([{"a": 1}, 2]), "orders");
        assert_eq!((rows.len(), under), (1, None));
        let (rows, under) =
            rows_and_shape(&json!({"orders": [{"a": 1}], "statistics": {}}), "orders");
        assert_eq!((rows.len(), under.as_deref()), (1, Some("orders")));
        let ids: HashSet<String> = ["1".to_string()].into_iter().collect();
        let kept = mine(
            vec![
                json!({"orderid": "1"}),
                json!({"orderid": "2", "strategy": "t"}),
                json!({"orderid": "3", "strategy": ""}),
            ],
            "t",
            &ids,
        );
        assert_eq!(kept.len(), 2);
        // No tag and no ids is no rows, never every untagged row.
        assert!(mine(vec![json!({"orderid": "3"})], "", &HashSet::new()).is_empty());
    }
}
