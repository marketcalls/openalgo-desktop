//! Trade books whose rows name the whole order's quantity beside what traded.
//! Shoonya and the other Noren brokers of its kind, and the XTS brokers, send
//! one row a fill and repeat the order on each: one row for a part of it reads
//! as all of it. The first findings of the review of the security fixes, 28
//! December, against the real app with the mock broker and those brokers' own
//! mappings.

use super::behind_books::WAYS;
use super::closes::Page;
use super::server_stop::{holding, long};
use super::*;
use openalgo_desktop_lib::brokers::families::noren::mapping::map_trade;
use openalgo_desktop_lib::brokers::families::xts::mapping::trades as xts_trades;
use openalgo_desktop_lib::brokers::types::Trade;
use openalgo_desktop_lib::brokers::{rmoney, shoonya};
use openalgo_desktop_lib::strategy::dispatch::{build_order, AppGateway};

const OPEN: &str = "open";

/// A fill as the broker sends it: the order's number and its whole quantity,
/// then the trade's number, side and quantity.
type Fill = (&'static str, i64, &'static str, &'static str, i64);

/// A Close of 130 of which 65 have traded, then the rest of it, and a Buy of
/// 65 that has filled.
const PART: Fill = ("MOCK-1", 130, "T1", "SELL", 65);
const REST: Fill = ("MOCK-1", 130, "T3", "SELL", 65);
const BOUGHT: Fill = ("MOCK-2", 65, "T2", "BUY", 65);

const BROKERS: [&str; 2] = ["Shoonya", "RMoney"];

fn as_sent_by(broker: &str, fills: &[Fill]) -> Vec<Trade> {
    let symbols = SymbolResolver::new();
    if broker == "Shoonya" {
        let row = |(order, of, trade, side, filled): &Fill| {
            json!({"stat": "Ok", "norenordno": order, "exch": "NFO", "tsym": OPT,
                "prd": "I", "trantype": &side[..1], "qty": of.to_string(),
                "avgprc": "100.00", "flqty": filled.to_string(), "flprc": "100.00",
                "flid": trade, "norentm": "10:42:00 03-10-2026"})
        };
        let rows = fills.iter().map(row);
        return rows
            .map(|r| map_trade(shoonya::config(), &r, &symbols))
            .collect();
    }
    let row = |(order, of, trade, side, filled): &Fill| {
        json!({"AppOrderID": order, "ExecutionID": trade, "ExchangeSegment": "NSEFO",
            "TradingSymbol": OPT, "ProductType": "MIS", "OrderSide": side,
            "OrderQuantity": of, "OrderAverageTradedPrice": 100.0,
            "LastTradedQuantity": filled, "LastTradedPrice": 100.0,
            "OrderGeneratedDateTime": "03-10-2026 10:42:00"})
    };
    let rows: Vec<Value> = fills.iter().map(row).collect();
    xts_trades(&json!(rows), &symbols, &rmoney::CONFIG.hooks)
}

impl Page {
    fn trade_rows(&self, broker: &str, fills: &[Fill]) {
        *self.h.mock.trade_book.lock() = Some(Ok(as_sent_by(broker, fills)));
    }

    /// A Close of 130 that is accepted, a Buy of 65 after it, and no order
    /// book from then on. The position book shows 130, which is what they
    /// leave when 65 of the Close and all of the Buy have filled.
    async fn out_in_part_and_in_again() -> Self {
        let p = holding(130).await;
        p.lists(&[OPT], "live");
        p.sells_by("Close", 130).await;
        p.order("BUY", 65).await;
        p
    }
}

/// 65 of the Close have traded and 65 rest at the broker. Its one row in the
/// trade book names 130, the order's quantity: that is no proof that all of it
/// has filled, and nothing is sold beside the 65 that rest.
#[tokio::test]
async fn a_part_is_not_the_whole_order_where_the_rows_name_the_orders_quantity() {
    use ChildState::{Filled, Working};
    for broker in BROKERS {
        for way in WAYS {
            let p = Page::out_in_part_and_in_again().await;
            p.trade_rows(broker, &[PART, BOUGHT]);
            p.blind_for(90).await;
            assert_eq!(p.states(), [Working, Filled], "{broker}, {way}");
            assert_eq!(p.sells_now(way).await, 0, "{broker}, {way}: 65 rest");
            let told = p.hears(&[OPT, "MOCK-1", "in your broker's app"]).await;
            assert!(told, "{broker}, {way}: {:?}", p.alerts());
        }
    }
}

/// A Close and a Buy of 130 have filled in two trades each, with the order's 130
/// on every row. The position is where it was, so only the trades can say it:
/// they add up to all of both orders, and the 130 that are held can be sold.
#[tokio::test]
async fn orders_that_filled_in_parts_are_over_where_the_rows_name_their_quantity() {
    let bought = |trade| ("MOCK-2", 130, trade, "BUY", 65);
    for broker in BROKERS {
        let p = holding(130).await;
        p.lists(&[OPT], "live");
        p.sells_by("Close", 130).await;
        p.order("BUY", 130).await;
        p.trade_rows(broker, &[PART, REST, bought("T2"), bought("T4")]);
        p.blind_for(90).await;
        assert!(p.states().is_empty(), "{broker}: {:?}", p.states());
        assert_eq!(p.stop(), long(95.0), "{broker}");
        assert_eq!(p.sells_now("the stop").await, 130, "{broker}");
    }
}

/// 65 of a Close of 130 have filled, OpenAlgo knows it, and the order has left
/// the order book. The one row for those 65 names 130. The trader can say that
/// the rest is over, unless there is a trade that OpenAlgo does not know.
#[tokio::test]
async fn a_known_part_can_be_marked_where_the_rows_name_the_orders_quantity() {
    for broker in BROKERS {
        for went_on in [false, true] {
            let p = holding(130).await;
            p.sells_by("Close", 130).await;
            p.order_book(&[("MOCK-1", "SELL", 130, OPEN)]);
            if let Some(Ok(rows)) = p.h.mock.order_book.lock().as_mut() {
                (rows[0].filled_quantity, rows[0].pending_quantity) = (65, 65);
            }
            p.h.clock.advance(chrono::Duration::seconds(1));
            p.h.ctx.reconciler.pass().await;
            let fills: &[Fill] = if went_on { &[PART, REST] } else { &[PART] };
            p.trade_rows(broker, fills);
            p.holds(&[(OPT, if went_on { 0 } else { 65 })]);
            p.passes_for(30, &[]).await;
            let marked = p.marks_the_held_one().await;
            assert_eq!(marked.is_err(), went_on, "{broker}: {marked:?}");
        }
    }
}

/// What a row says has traded reaches the checks of orders alone: the book
/// that the pages list from keeps the web's row. Each row of the sandbox's
/// book is one fill.
#[tokio::test]
async fn what_a_row_proves_is_told_to_the_checks_alone() {
    let h = H::new().await;
    let gateway = AppGateway::new(Arc::downgrade(&h.ctx));
    *h.mock.trade_book.lock() = Some(Ok(as_sent_by("Shoonya", &[PART])));
    let order = build_order("SBIN", "NSE", "BUY", 6, "MIS", "t", "MARKET");
    let sent = gateway.place(RunMode::Sandbox, &order).await;
    assert!(sent.ok, "{sent:?}");
    for (mode, quantity, fill) in [(RunMode::Live, 130, 65), (RunMode::Sandbox, 6, 6)] {
        let proof = gateway.trades(mode).await.unwrap()["data"][0].clone();
        let row = (&proof["quantity"], &proof["fill"]);
        assert_eq!(row, (&json!(quantity), &json!(fill)), "{mode:?}: {proof}");
        let listed = gateway.book(mode, Book::Trades).await.unwrap();
        assert_eq!(listed["data"][0]["quantity"], json!(quantity));
        assert!(listed["data"][0].get("fill").is_none(), "{listed}");
    }
}
