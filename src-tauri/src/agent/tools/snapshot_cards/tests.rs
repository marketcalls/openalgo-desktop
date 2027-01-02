//! The cards the data tools draw of what they read: what each carries, what
//! the model is told, and when none is drawn.

use super::*;
use crate::agent::contract::frames::Frame;
use crate::agent::contract::tool::Surface;
use crate::agent::contract::viz::{VizSink, MAX_TURN_CHARTS};
use crate::agent::tools::testkit::{body, future_rows, Kit};
use crate::agent::tools::{account, market, viz};
use crate::brokers::types::{Candle, Quote};

fn quote(symbol: &str, exchange: &str, ltp: f64) -> Quote {
    Quote {
        symbol: symbol.into(),
        exchange: exchange.into(),
        ltp,
        open: ltp - 10.0,
        high: ltp + 5.0,
        low: ltp - 12.0,
        close: ltp - 8.0,
        volume: 1000,
        ..Default::default()
    }
}

/// The frames a call left, as (kind, spec, title, source).
fn drawn(ctx: &ToolCtx) -> Vec<(String, Map<String, Value>, String, String)> {
    ctx.viz
        .drain()
        .into_iter()
        .filter_map(|frame| match frame {
            Frame::Viz {
                kind,
                spec,
                title,
                source,
            } => Some((kind, spec, title, source)),
            _ => None,
        })
        .collect()
}

fn says(answer: &ToolOutcome, line: &str) -> bool {
    answer.text().ends_with(&format!("\n{line}"))
}

fn infy() -> Value {
    json!({"symbol": "INFY", "exchange": "NSE"})
}

#[tokio::test]
async fn a_quote_is_drawn_from_the_tools_own_answer_once() {
    let kit = Kit::new();
    kit.mock.set_quote(quote("INFY", "NSE", 1520.5));
    let ctx = kit.ctx(Surface::Chat);
    let answer = kit.call_in(&market::GROUP, &ctx, "get_quote", infy()).await;
    assert!(says(&answer, CARD_SHOWN), "{}", answer.text());
    let cards = drawn(&ctx);
    let [(kind, spec, title, source)] = cards.as_slice() else {
        panic!("{:?}", cards)
    };
    assert_eq!(kind, "snapshot");
    assert_eq!(
        (title.as_str(), source.as_str()),
        ("Quote INFY", "Quote INFY")
    );
    assert_eq!(spec["read"], "quotes");
    assert_eq!(spec["args"], infy());
    assert_eq!(spec["data"], body(&answer));
    assert_eq!(spec["data"]["quote"]["ltp"], 1520.5);
    assert_eq!(spec["mode"], "live");
    assert_eq!(spec["resolved"], json!([]));
    // 10:00 IST on 9 October 2026.
    assert_eq!(spec["as_of"], 1_791_520_200.0);
    // The same read again in this answer: one card, and the model still
    // knows it is there.
    let again = kit.call_in(&market::GROUP, &ctx, "get_quote", infy()).await;
    assert!(says(&again, CARD_SHOWN));
    assert!(drawn(&ctx).is_empty());
}

/// The heading names the contract, so a future's price is never taken for a
/// spot price.
#[tokio::test]
async fn a_bare_commodity_names_its_contract_on_the_card() {
    let kit = Kit::new();
    kit.app().symbols.load(future_rows());
    kit.mock
        .set_quote(quote("CRUDEOIL19OCT26FUT", "MCX", 5421.0));
    let ctx = kit.ctx(Surface::Chat);
    let asked = json!({"symbol": "CRUDEOIL", "exchange": "MCX"});
    let answer = kit.call_in(&market::GROUP, &ctx, "get_quote", asked).await;
    let (_, spec, title, source) = drawn(&ctx).remove(0);
    assert_eq!(title, "CRUDEOIL, near month: CRUDEOIL19OCT26FUT");
    assert_eq!(source, "Quote CRUDEOIL19OCT26FUT");
    assert_eq!(spec["args"]["symbol"], "CRUDEOIL19OCT26FUT");
    assert_eq!(spec["resolved"][0]["from"], "CRUDEOIL");
    assert_eq!(spec["resolved"][0]["expiry"], "19-OCT-26");
    let told = body(&answer);
    assert_eq!(told["symbol"], "CRUDEOIL19OCT26FUT");
    assert!(told["notices"][0]
        .as_str()
        .is_some_and(|n| n.ends_with("not a spot price.")));
}

#[tokio::test]
async fn several_quotes_are_one_card() {
    let kit = Kit::new();
    kit.app().symbols.load(future_rows());
    kit.mock.set_quote(quote("INFY", "NSE", 1520.5));
    kit.mock
        .set_quote(quote("CRUDEOIL19OCT26FUT", "MCX", 5421.0));
    let ctx = kit.ctx(Surface::Chat);
    let asked = json!({"symbols": "NSE:INFY, MCX:CRUDEOIL, MCX:CRUDEOIL"});
    kit.call_in(&market::GROUP, &ctx, "get_quotes", asked).await;
    let (_, spec, title, _) = drawn(&ctx).remove(0);
    assert_eq!(title, "Quotes INFY, CRUDEOIL19OCT26FUT");
    assert_eq!(spec["read"], "multi_quotes");
    assert_eq!(
        spec["args"],
        json!({"symbols": [
            {"symbol": "INFY", "exchange": "NSE"},
            {"symbol": "CRUDEOIL19OCT26FUT", "exchange": "MCX"},
        ]})
    );
    assert_eq!(spec["resolved"].as_array().map(Vec::len), Some(1));
}

/// The account's cards say which account they are of, and a book with
/// nothing in it is an answer.
#[tokio::test]
async fn an_account_card_says_its_mode_and_an_empty_book_is_drawn() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    kit.call_in(&account::GROUP, &ctx, "get_positions", json!({}))
        .await;
    let (_, spec, title, _) = drawn(&ctx).remove(0);
    assert_eq!(
        (title.as_str(), &spec["mode"]),
        ("Positions", &json!("live"))
    );
    assert_eq!(spec["data"]["positions"], json!([]));
    kit.analyzer(true);
    for (tool, read) in [
        ("get_funds", "funds"),
        ("get_holdings", "holdings"),
        ("get_orderbook", "order_book"),
    ] {
        let answer = kit.call_in(&account::GROUP, &ctx, tool, json!({})).await;
        assert!(says(&answer, CARD_SHOWN), "{}", tool);
        let (_, spec, ..) = drawn(&ctx).remove(0);
        assert_eq!(spec["read"], read);
        assert_eq!(spec["mode"], "analyze", "{}", tool);
        assert_eq!(spec["data"]["mode"], "analyze", "{}", tool);
    }
    // The trade book has no card.
    let answer = kit
        .call_in(&account::GROUP, &ctx, "get_tradebook", json!({}))
        .await;
    assert!(!says(&answer, CARD_SHOWN) && drawn(&ctx).is_empty());
}

/// No card is claimed where none is drawn: the model only wanted the
/// figures, the read failed, or the surface shows none.
#[tokio::test]
async fn no_card_is_claimed_where_none_is_drawn() {
    let kit = Kit::new();
    kit.mock.set_quote(quote("INFY", "NSE", 1520.5));
    let ctx = kit.ctx(Surface::Chat);
    let quiet = json!({"symbol": "INFY", "exchange": "NSE", "display": false});
    let answer = kit.call_in(&market::GROUP, &ctx, "get_quote", quiet).await;
    assert!(answer.is_ok() && !says(&answer, CARD_SHOWN));
    let unquoted = json!({"symbol": "SBIN", "exchange": "NSE"});
    let answer = kit
        .call_in(&market::GROUP, &ctx, "get_quote", unquoted)
        .await;
    assert!(!answer.is_ok() && !says(&answer, CARD_SHOWN));
    assert!(drawn(&ctx).is_empty());
    let mut bare = kit.ctx(Surface::Chat);
    bare.viz = VizSink::none();
    let answer = kit
        .call_in(&market::GROUP, &bare, "get_quote", infy())
        .await;
    assert!(answer.is_ok() && !says(&answer, CARD_SHOWN));
}

fn candles() -> Vec<Candle> {
    // Daily candles of 1 to 9 October 2026, at 00:00 IST.
    (0..9)
        .map(|i| Candle {
            timestamp: 1_790_793_000 + i * 86_400,
            open: 100.0 + i as f64,
            high: 105.0 + i as f64,
            low: 95.0 + i as f64,
            close: 101.0 + i as f64,
            volume: 1000,
            oi: 0,
        })
        .collect()
}

/// `get_history` draws the chart `plot_price_chart` draws, and one range is
/// drawn once whichever tool came first.
#[tokio::test]
async fn a_history_is_charted_once_with_the_price_charts_own_spec() {
    let kit = Kit::new();
    *kit.mock.history.lock() = Some(Ok(candles()));
    let ctx = kit.ctx(Surface::Chat);
    let answer = kit
        .call_in(&market::GROUP, &ctx, "get_history", infy())
        .await;
    assert!(says(&answer, CHART_SHOWN), "{}", answer.text());
    let (kind, by_history, title, source) = drawn(&ctx).remove(0);
    assert_eq!(
        (kind.as_str(), title.as_str(), source.as_str()),
        ("candles", "INFY NSE D", "history_service")
    );
    assert_eq!(by_history["tick_size"], 0.05);
    assert_eq!(by_history["reference_close"], 101.0);
    assert_eq!(by_history["reference_source"], "first_bar");
    kit.call_in(&market::GROUP, &ctx, "get_history", infy())
        .await;
    assert!(drawn(&ctx).is_empty(), "charted already");

    let ctx = kit.ctx(Surface::Chat);
    kit.call_in(&viz::GROUP, &ctx, "plot_price_chart", infy())
        .await;
    let (_, by_plot, ..) = drawn(&ctx).remove(0);
    assert_eq!(by_plot, by_history);
    let answer = kit
        .call_in(&market::GROUP, &ctx, "get_history", infy())
        .await;
    assert!(says(&answer, CHART_SHOWN) && drawn(&ctx).is_empty());
}

/// The fifth chart of an answer is left out, and the model is told so.
#[tokio::test]
async fn a_chart_past_the_answers_four_is_said_to_be_left_out() {
    let kit = Kit::new();
    *kit.mock.history.lock() = Some(Ok(candles()));
    let ctx = kit.ctx(Surface::Chat);
    let range =
        |sessions: usize| json!({"symbol": "INFY", "exchange": "NSE", "sessions": sessions});
    for sessions in 1..=MAX_TURN_CHARTS {
        let answer = kit
            .call_in(&market::GROUP, &ctx, "get_history", range(sessions))
            .await;
        assert!(says(&answer, CHART_SHOWN));
        let (_, spec, ..) = drawn(&ctx).remove(0);
        assert_eq!(spec["bar_count"], sessions);
    }
    let left_out = "The chart for INFY is left out: an answer shows at most 4 charts.";
    let answer = kit
        .call_in(&market::GROUP, &ctx, "get_history", range(5))
        .await;
    assert!(says(&answer, left_out), "{}", answer.text());
    assert_eq!(body(&answer)["rows_total"], 5);
    let plotted = kit
        .call_in(&viz::GROUP, &ctx, "plot_price_chart", range(5))
        .await;
    assert!(plotted.text().contains(left_out) && drawn(&ctx).is_empty());
}
