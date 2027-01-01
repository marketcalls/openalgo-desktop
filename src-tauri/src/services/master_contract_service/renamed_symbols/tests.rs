//! A sandbox and a strategy book written while Zerodha's master named NSE
//! series stocks by Kite's tradingsymbol (HFCL-BE, EMBASSY-RR) keep working
//! after the master that stores them under their base symbol (web
//! openalgo#2463): the held quantities move to HFCL and EMBASSY, where an
//! order can close and net them.

use super::super::{download, load_cached};
use crate::brokers::mock::MockBroker;
use crate::brokers::types::AuthToken;
use crate::brokers::{Broker, BrokerRegistry};
use crate::sandbox::{OrderRequest, Quote};
use crate::state::testing::{build, TestCtx};
use crate::strategy::book::{BookFill, BookOrder, StrategyBook, StrategyLeg};
use crate::strategy::RunMode;
use chrono::TimeZone;
use rusqlite::params;
use rust_decimal_macros::dec;
use std::sync::Arc;

const KITE_HEADER: &str = "instrument_token,exchange_token,tradingsymbol,name,last_price,\
                           expiry,strike,tick_size,lot_size,instrument_type,segment,exchange";

/// Zerodha's master as the series strip leaves it: HFCL and EMBASSY under
/// their base symbol, DUAL-BE kept because DUAL is another stock's symbol.
fn zerodha_master() -> Vec<crate::brokers::types::SymbolData> {
    let rows = [
        (1, "RELIANCE"),
        (2, "HFCL-BE"),
        (3, "EMBASSY-RR"),
        (4, "DUAL"),
        (5, "DUAL-BE"),
    ]
    .map(|(token, ts)| format!("{token},{token},{ts},{ts},0,,0,0.05,1,EQ,NSE,NSE"));
    let csv = format!("{KITE_HEADER}\n{}\n", rows.join("\n"));
    crate::brokers::zerodha::master_contract::parse_instruments(&csv).unwrap()
}

fn signed_in_to_zerodha() -> (TestCtx, Arc<dyn Broker>) {
    let zerodha = Arc::new(MockBroker::new("zerodha"));
    *zerodha.master.lock() = Some(Ok(zerodha_master()));
    let now = chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2026, 10, 5, 10, 0, 0)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let zerodha: Arc<dyn Broker> = zerodha;
    let t = build(BrokerRegistry::with(vec![zerodha.clone()]), now);
    t.ctx.set_broker_session(Some(crate::state::BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: crate::security::Secret::new("t"),
        feed_token: None,
        user_id: "AB1".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    (t, zerodha)
}

/// The rows the previous build wrote, in its own column formats.
fn populate_previous_build(t: &TestCtx) {
    let user = t.ctx.sandbox.user_id().to_string();
    let at = "2026-10-01 10:00:00";
    t.ctx
        .sandbox
        .db()
        .with_tx(|tx| {
            tx.execute(
                "INSERT INTO sandbox_holdings (user_id, symbol, exchange, quantity, average_price,
                   settlement_date, created_at, updated_at)
                 VALUES (?1, 'HFCL-BE', 'NSE', 100, '250', '2026-10-02', ?2, ?2)",
                params![user, at],
            )?;
            for (symbol, quantity) in [("EMBASSY-RR", 40), ("DUAL-BE", 10)] {
                tx.execute(
                    "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity,
                       average_price, created_at, updated_at)
                     VALUES (?1, ?2, 'NSE', 'CNC', ?3, '380', ?4, ?4)",
                    params![user, symbol, quantity, at],
                )?;
            }
            tx.execute(
                "INSERT INTO sandbox_orders (orderid, user_id, symbol, exchange, action, quantity,
                   price, price_type, product, order_status, pending_quantity, order_timestamp,
                   update_timestamp)
                 VALUES ('20261001000001', ?1, 'HFCL-BE', 'NSE', 'BUY', 10, '240', 'LIMIT', 'CNC',
                   'open', 10, ?2, ?2)",
                params![user, at],
            )?;
            tx.execute(
                "INSERT INTO sandbox_trades (tradeid, orderid, user_id, symbol, exchange, action,
                   quantity, price, product, trade_timestamp)
                 VALUES ('T1', '20260930000001', ?1, 'HFCL-BE', 'NSE', 'BUY', 100, '250', 'CNC', ?2)",
                params![user, at],
            )?;
            tx.execute(
                "INSERT INTO sandbox_gtt (gtt_id, user_id, trigger_type, symbol, exchange,
                   created_at, updated_at)
                 VALUES ('G1', ?1, 'single', 'HFCL-BE', 'NSE', ?2, ?2)",
                params![user, at],
            )?;
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
    let book = &t.ctx.strategy.book;
    let contract = ["HFCL-BE", "NSE", "CNC"];
    trade(book, ("K1", "swing"), contract, ("BUY", 100.0, 250.0));
}

/// A strategy's order in one contract, filled whole.
fn trade(
    book: &StrategyBook,
    (orderid, strategy): (&str, &str),
    [symbol, exchange, product]: [&str; 3],
    (action, quantity, price): (&str, f64, f64),
) {
    book.record_order(&BookOrder {
        orderid,
        mode: RunMode::Sandbox,
        user_id: "u",
        strategy,
        symbol,
        exchange,
        product,
    })
    .unwrap();
    book.apply_fill(&BookFill {
        orderid,
        mode: RunMode::Sandbox,
        filled_quantity: quantity,
        average_price: price,
        action,
        completes_order: true,
    })
    .unwrap()
    .unwrap();
}

fn legs_of(book: &StrategyBook, strategy: &str) -> Vec<StrategyLeg> {
    book.counted_legs(RunMode::Sandbox, Some(strategy))
        .unwrap()
        .0
}

fn sandbox_symbols(t: &TestCtx, table: &str) -> Vec<String> {
    t.ctx
        .sandbox
        .db()
        .with_conn(|c| {
            let mut stmt = c.prepare(&format!("SELECT symbol FROM {table} ORDER BY id"))?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()
        })
        .unwrap()
}

fn sell_hfcl() -> OrderRequest {
    OrderRequest {
        symbol: "HFCL".into(),
        exchange: "NSE".into(),
        action: "SELL".into(),
        quantity: 100.into(),
        price: None,
        trigger_price: None,
        price_type: "MARKET".into(),
        product: "CNC".into(),
        strategy: String::new(),
    }
}

/// The download moves every sandbox row and the strategy book's leg to the
/// base symbol; a CNC sell of HFCL then sells the holding, and an exit of
/// HFCL closes the leg instead of opening a short one beside it.
#[tokio::test]
async fn held_quantities_follow_the_stock_to_its_base_symbol() {
    let (t, zerodha) = signed_in_to_zerodha();
    populate_previous_build(&t);
    download(&t.ctx, &zerodha, &AuthToken::new("t"))
        .await
        .unwrap();

    assert_eq!(sandbox_symbols(&t, "sandbox_holdings"), ["HFCL"]);
    assert_eq!(
        sandbox_symbols(&t, "sandbox_positions"),
        ["EMBASSY", "DUAL-BE"]
    );
    assert_eq!(sandbox_symbols(&t, "sandbox_orders"), ["HFCL"]);
    assert_eq!(sandbox_symbols(&t, "sandbox_trades"), ["HFCL"]);
    assert_eq!(sandbox_symbols(&t, "sandbox_gtt"), ["HFCL"]);

    let placed = t
        .ctx
        .sandbox
        .place_order_with_quote(sell_hfcl(), Quote::ltp(dec!(260)))
        .await
        .unwrap();
    let (status, reason): (String, Option<String>) = t
        .ctx
        .sandbox
        .db()
        .with_conn(|c| {
            c.query_row(
                "SELECT order_status, rejection_reason FROM sandbox_orders WHERE orderid = ?1",
                [&placed.orderid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
        .unwrap();
    assert_eq!(status, "complete", "{reason:?}");

    let book = &t.ctx.strategy.book;
    let contract = ["HFCL", "NSE", "CNC"];
    trade(book, ("K2", "swing"), contract, ("SELL", 100.0, 260.0));
    let legs = legs_of(book, "swing");
    assert_eq!(legs.len(), 1, "{legs:?}");
    assert_eq!(legs[0].symbol, "HFCL");
    assert_eq!(legs[0].quantity, 0.0, "{legs:?}");
    assert_eq!(legs[0].realized_pnl, 1000.0, "{legs:?}");
}

/// The stored master's load moves too, so a row written under the old
/// symbol after the download (an order in flight across it), or a move
/// the app quit before, is made up at the next start.
#[tokio::test]
async fn loading_the_stored_master_moves_what_the_download_missed() {
    let (t, zerodha) = signed_in_to_zerodha();
    download(&t.ctx, &zerodha, &AuthToken::new("t"))
        .await
        .unwrap();
    populate_previous_build(&t);
    t.ctx.clear_symbol_cache();
    assert_eq!(load_cached(&t.ctx, "zerodha").await.unwrap(), 5);
    assert_eq!(sandbox_symbols(&t, "sandbox_holdings"), ["HFCL"]);
    let legs = legs_of(&t.ctx.strategy.book, "swing");
    assert_eq!(legs[0].symbol, "HFCL", "{legs:?}");
}

/// Angel's master as the strike text leaves it now (web openalgo#2515):
/// EURUSD 1.05 and SAIL 100.05 carry the strike as written.
fn angel_master() -> Vec<crate::brokers::types::SymbolData> {
    let row = |token: &str, symbol: &str, name: &str, exch: &str, itype: &str, strike: &str| {
        serde_json::json!({
            "token": token, "symbol": symbol, "name": name, "expiry": "29DEC2026",
            "strike": strike, "lotsize": "1", "instrumenttype": itype, "exch_seg": exch,
            "tick_size": "25.000000",
        })
    };
    let rows = [
        row(
            "1",
            "EURUSD26DEC1.05CE",
            "EURUSD",
            "CDS",
            "OPTCUR",
            "10500000.000000",
        ),
        row(
            "7",
            "SAIL26DEC100.05CE",
            "SAIL",
            "BFO",
            "OPTSTK",
            "10005.000000",
        ),
    ];
    crate::brokers::angel::master_contract::parse_master(&serde_json::to_vec(&rows).unwrap())
        .unwrap()
}

/// The download moves a sandbox position, a sandbox GTT and the strategy
/// book's leg saved under Angel's old strike text (EURUSD29DEC2615CE,
/// SAIL29DEC261005CE) to the symbol as written, where an order can close
/// and net them. A desktop deviation: the web moves nothing.
#[tokio::test]
async fn held_quantities_follow_an_option_to_its_strike_as_written() {
    let angel = Arc::new(MockBroker::new("angel"));
    *angel.master.lock() = Some(Ok(angel_master()));
    let now = chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2026, 12, 5, 10, 0, 0)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let angel: Arc<dyn Broker> = angel;
    let t = build(BrokerRegistry::with(vec![angel.clone()]), now);
    let user = t.ctx.sandbox.user_id().to_string();
    let at = "2026-12-01 10:00:00";
    t.ctx
        .sandbox
        .db()
        .with_tx(|tx| {
            tx.execute(
                "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity,
                   average_price, created_at, updated_at)
                 VALUES (?1, 'EURUSD29DEC2615CE', 'CDS', 'NRML', 1, '0.01', ?2, ?2)",
                params![user, at],
            )?;
            tx.execute(
                "INSERT INTO sandbox_gtt (gtt_id, user_id, trigger_type, symbol, exchange,
                   created_at, updated_at)
                 VALUES ('G1', ?1, 'single', 'SAIL29DEC261005CE', 'BFO', ?2, ?2)",
                params![user, at],
            )?;
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
    let book = &t.ctx.strategy.book;
    let contract = ["SAIL29DEC261005CE", "BFO", "NRML"];
    trade(book, ("K1", "sail"), contract, ("BUY", 100.0, 2.5));

    download(&t.ctx, &angel, &AuthToken::new("t"))
        .await
        .unwrap();

    assert_eq!(
        sandbox_symbols(&t, "sandbox_positions"),
        ["EURUSD29DEC261.05CE"]
    );
    assert_eq!(sandbox_symbols(&t, "sandbox_gtt"), ["SAIL29DEC26100.05CE"]);
    let legs = legs_of(book, "sail");
    assert_eq!(legs[0].symbol, "SAIL29DEC26100.05CE", "{legs:?}");
}

/// AliceBlue's master from its own list (#273), read on 24 December 2026.
fn aliceblue_master() -> Vec<crate::brokers::types::SymbolData> {
    use crate::brokers::aliceblue::master_contract::parse_exchange_csv;
    let list = |file: &str, csv: &str| parse_exchange_csv(file, csv);
    let mut rows = list(
        "BFO",
        include_str!("../../../../tests/fixtures/brokers/aliceblue/BFO.csv"),
    );
    rows.extend(list(
        "CDS",
        include_str!("../../../../tests/fixtures/brokers/aliceblue/CDS.csv"),
    ));
    rows
}

/// What 1.0.14 saved from AliceBlue's list follows the contract to its symbol
/// of today, in the sandbox and the strategy book: BSE names with the day's
/// ordinal, with and without the year (#273), and EURUSD 1.05, whose strike
/// the list's own column gives as 15. A position of a contract that expired in
/// an earlier year stays where it is. A desktop deviation: the web moves
/// nothing.
#[tokio::test]
async fn held_quantities_follow_aliceblues_contracts_to_their_symbols() {
    let aliceblue = Arc::new(MockBroker::new("aliceblue"));
    *aliceblue.master.lock() = Some(Ok(aliceblue_master()));
    let now = chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2026, 12, 24, 10, 0, 0)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let aliceblue: Arc<dyn Broker> = aliceblue;
    let t = build(BrokerRegistry::with(vec![aliceblue.clone()]), now);
    let user = t.ctx.sandbox.user_id().to_string();
    let positions = [
        ("SENSEX14thJAN2775800CE", "BFO", "2026-12-23 10:00:00"),
        ("CANBK31stDEC112.5CE", "BFO", "2026-12-23 10:00:00"),
        ("EURUSD29DEC2615CE", "CDS", "2026-12-23 10:00:00"),
        ("APLAPOLLO31stDEC1340CE", "BFO", "2025-12-23 10:00:00"),
    ];
    t.ctx
        .sandbox
        .db()
        .with_tx(|tx| {
            for (symbol, exchange, at) in positions {
                tx.execute(
                    "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity,
                       average_price, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'NRML', 25, '10', ?4, ?4)",
                    params![user, symbol, exchange, at],
                )?;
            }
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
    let book = &t.ctx.strategy.book;
    let contract = ["SENSEX28thJAN27FUT", "BFO", "NRML"];
    trade(book, ("K1", "sensex"), contract, ("BUY", 25.0, 85000.0));

    download(&t.ctx, &aliceblue, &AuthToken::new("t"))
        .await
        .unwrap();

    assert_eq!(
        sandbox_symbols(&t, "sandbox_positions"),
        [
            "SENSEX14JAN2775800CE",
            "CANBK31DEC26112.5CE",
            "EURUSD29DEC261.05CE",
            "APLAPOLLO31stDEC1340CE",
        ]
    );
    let legs = legs_of(book, "sensex");
    assert_eq!(legs[0].symbol, "SENSEX28JAN27FUT", "{legs:?}");
}

/// A Sensex 50 option and an M&M future saved under the cut names of
/// Shoonya's old master (web openalgo#3001) follow their contracts, in the
/// sandbox and the strategy book. A row saved as a Sensex future stays one.
/// A desktop deviation: the web moves nothing.
#[tokio::test]
async fn held_quantities_follow_shoonyas_bse_contracts_to_their_whole_names() {
    let rows = [
        (1, 75, "SENSEX5027JANFUT", "XX", 0),
        (2, 25, "SENSEX27JANFUT", "XX", 0),
        (3, 75, "SENSEX5027JAN28400PE", "PE", 28400),
        (4, 200, "M&M27JANFUT", "XX", 0),
    ]
    .map(|(token, lot, tsym, option, strike)| {
        format!("BFO,{token},{lot},CODE,{tsym},28-JAN-2027,FUTIDX,{option},{strike},0.05,")
    });
    let file = format!(
        "Exchange,Token,LotSize,Symbol,TradingSymbol,Expiry,Instrument,OptionType,StrikePrice,TickSize,\n{}\n",
        rows.join("\n")
    );
    let config = crate::brokers::shoonya::config();
    let master = crate::brokers::families::noren::master_contract::parse_file(config, "BFO", &file);
    let shoonya = Arc::new(MockBroker::new("shoonya"));
    *shoonya.master.lock() = Some(Ok(master));
    let now = chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(2027, 1, 4, 10, 0, 0)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let shoonya: Arc<dyn Broker> = shoonya;
    let t = build(BrokerRegistry::with(vec![shoonya.clone()]), now);
    let user = t.ctx.sandbox.user_id().to_string();
    t.ctx
        .sandbox
        .db()
        .with_tx(|tx| {
            for symbol in ["SENSEX28JAN2728400PE", "SENSEX28JAN27FUT"] {
                tx.execute(
                    "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity,
                       average_price, created_at, updated_at)
                     VALUES (?1, ?2, 'BFO', 'NRML', 75, '10', ?3, ?3)",
                    params![user, symbol, "2026-12-30 10:00:00"],
                )?;
            }
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
    let book = &t.ctx.strategy.book;
    let contract = ["M28JAN27FUT", "BFO", "NRML"];
    trade(book, ("K1", "mnm"), contract, ("BUY", 200.0, 3600.0));

    download(&t.ctx, &shoonya, &AuthToken::new("t"))
        .await
        .unwrap();

    assert_eq!(
        sandbox_symbols(&t, "sandbox_positions"),
        ["SENSEX5028JAN2728400PE", "SENSEX28JAN27FUT"]
    );
    let legs = legs_of(book, "mnm");
    assert_eq!(legs[0].symbol, "M&M28JAN27FUT", "{legs:?}");
}
