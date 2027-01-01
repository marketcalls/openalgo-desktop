//! What a card may read, and one read end to end: the same tool, route and
//! figures as the Agent's own.

use super::read::{read, ViewAnswer};
use super::registry::{view, RefusedState, ViewRefused};
use crate::agent::conversations::store::create_conversation;
use crate::agent::tools::testkit::{map, Kit};
use crate::brokers::types::{Candle, Quote};
use serde_json::{json, Value};

/// A conversation of `user`'s.
fn chat(kit: &Kit, user: &str) -> Option<i64> {
    let app = kit.app();
    let conn = app.sqlite.conn().unwrap_or_else(|e| panic!("{:?}", e));
    let opened = create_conversation(&conn, user, None, "chat", app.now());
    Some(opened.unwrap_or_else(|e| panic!("{:?}", e)).id)
}

async fn ask(kit: &Kit, name: &str, args: Value) -> Result<ViewAnswer, ViewRefused> {
    read(kit.app(), "trader", chat(kit, "trader"), name, Some(&args)).await
}

fn refusal(answer: Result<ViewAnswer, ViewRefused>) -> ViewRefused {
    match answer {
        Err(refused) => refused,
        Ok(read) => panic!("expected a refusal, got {:?}", read),
    }
}

#[tokio::test]
async fn a_card_reads_what_the_agents_own_tool_reads() {
    let kit = Kit::new();
    kit.mock.set_quote(Quote {
        symbol: "INFY".into(),
        exchange: "NSE".into(),
        ltp: 1520.5,
        close: 1510.0,
        ..Default::default()
    });
    let args = json!({"symbol": "INFY", "exchange": "NSE"});
    let answer = ask(&kit, "quotes", args).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Quote INFY");
    assert_eq!(answer.data["quote"]["ltp"], 1520.5);
    assert_eq!(answer.as_of, 1_791_520_200.0);
}

/// The account is read again each time, in the mode that is on then.
#[tokio::test]
async fn an_account_read_is_never_an_earlier_one() {
    let kit = Kit::new();
    let mode = |r: Result<ViewAnswer, ViewRefused>| {
        r.map(|a| a.data["mode"].clone())
            .unwrap_or_else(|r| panic!("{:?}", r))
    };
    assert_eq!(mode(ask(&kit, "positions", json!({})).await), "live");
    kit.analyzer(true);
    assert_eq!(mode(ask(&kit, "positions", json!({})).await), "analyze");
}

/// The trend line's reference is the previous session's close, as on the
/// price chart: 1,499.50 from the daily candle, not the last five-minute
/// bar's 1,504.
#[tokio::test]
async fn a_trend_line_knows_the_previous_close() {
    let kit = Kit::new();
    let bar = |timestamp: i64, close: f64| Candle {
        timestamp,
        open: close,
        high: close,
        low: close,
        close,
        volume: 1,
        oi: 0,
    };
    let mut answers = kit.mock.history_by_interval.lock();
    answers.insert(
        "5m".into(),
        vec![
            bar(1_791_431_100, 1504.0),
            bar(1_791_517_500, 1510.0),
            bar(1_791_517_800, 1512.0),
        ],
    );
    answers.insert("D".into(), vec![bar(1_791_397_800, 1499.5)]);
    drop(answers);
    let args = json!({"symbol": "INFY", "exchange": "NSE", "interval": "5m", "start_date": "2026-10-02", "end_date": "2026-10-09", "sessions": 1});
    let answer = ask(&kit, "history", args).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Candles INFY 5m");
    assert_eq!(answer.data["candles"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer.data["reference_close"], 1499.5);
    assert_eq!(answer.data["reference_source"], "previous_close");
}

/// Nothing that writes can be named, nobody else's chat can be read, and a
/// broker's failure is told in the trader's words.
#[tokio::test]
async fn a_read_outside_the_registry_or_the_chat_is_refused() {
    let kit = Kit::new();
    for name in ["place_order", "get_quote", "trade_book", "", "mcp:x/y"] {
        let refused = refusal(ask(&kit, name, json!({})).await);
        assert_eq!(
            (refused.status, refused.state),
            (404, RefusedState::Refused)
        );
    }
    let args = json!({"symbol": "INFY", "exchange": "NSE"});
    for conversation in [chat(&kit, "someone-else"), Some(999), None] {
        let answer = read(kit.app(), "trader", conversation, "quotes", Some(&args)).await;
        assert_eq!(refusal(answer).message, "That chat is not here.");
    }
    let refused = refusal(ask(&kit, "quotes", args).await);
    assert_eq!(
        (refused.status, refused.state, refused.message.as_str()),
        (
            422,
            RefusedState::Failed,
            "Quote INFY could not be read just now. Check that your broker is connected, then try again."
        )
    );
}

#[test]
fn arguments_are_the_reads_own_of_its_types_and_small() {
    let quotes = view("quotes").unwrap_or_else(|| panic!("no quotes"));
    let said = |args: Value| match quotes.checked_args(Some(&args)) {
        Err(refused) => refused.message,
        Ok(args) => format!("{:?}", args),
    };
    assert_eq!(
        said(json!(["INFY"])),
        "This view's arguments are not a set of named values."
    );
    assert_eq!(
        said(json!({"symbol": "INFY", "exchange": "NSE", "apikey": "x", "action": "BUY"})),
        "Quote does not take action, apikey."
    );
    assert_eq!(said(json!({"symbol": "INFY"})), "Quote needs exchange.");
    let wrong = "Quote: symbol has the wrong type or is too long.";
    assert_eq!(said(json!({"symbol": 5, "exchange": "NSE"})), wrong);
    assert_eq!(
        said(json!({"symbol": "X".repeat(121), "exchange": "NSE"})),
        wrong
    );
    let many = view("multi_quotes").unwrap_or_else(|| panic!("no multi_quotes"));
    let list = |n: usize| json!({"symbols": vec![json!({"symbol": "INFY", "exchange": "NSE"}); n]});
    assert!(many.checked_args(Some(&list(40))).is_ok());
    assert!(many.checked_args(Some(&list(41))).is_err());
    let deep = json!({"symbols": [[[[["INFY"]]]]]});
    assert!(many.checked_args(Some(&deep)).is_err());
    let named = |symbols: Value| many.subject_of(&map(json!({"symbols": symbols})));
    assert_eq!(
        named(json!([{"symbol": "A"}, {"symbol": "B"}, {"symbol": "C"}, {"symbol": "D"}])),
        "Quotes A, B, C and more"
    );
}
