//! What a card may read, and one read end to end: the same tool, route and
//! figures as the Agent's own.

use super::read::{read, ViewAnswer};
use super::registry::{view, RefusedState, ViewRefused, VIEWS};
use crate::agent::bots::service as bots;
use crate::agent::conversations::store::{
    create_conversation, insert_conversation, NewConversation,
};
use crate::agent::tools::testkit::{map, Kit};
use crate::brokers::types::{Candle, Quote, Trade, Traded};
use serde_json::{json, Map, Value};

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

/// The same read from a chat of a bot made with these fields.
async fn ask_in(kit: &Kit, bot: Value, name: &str) -> Result<ViewAnswer, ViewRefused> {
    let app = kit.app();
    let made = bots::create(app, "trader", map(bot)).await;
    let made = made.unwrap_or_else(|_| panic!("the bot was refused"));
    let new = NewConversation {
        user: "trader".into(),
        title: None,
        surface: "chat".into(),
        bot_id: made["data"]["id"].as_i64(),
    };
    let chat = {
        let conn = app.sqlite.conn().unwrap_or_else(|e| panic!("{:?}", e));
        insert_conversation(&conn, &new, app.now()).unwrap_or_else(|e| panic!("{:?}", e))
    };
    read(app, "trader", Some(chat.id), name, Some(&json!({}))).await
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

/// The account is read again each time, in the mode that is on then, and the
/// line under the view says when it was the sandbox's.
#[tokio::test]
async fn an_account_read_is_never_an_earlier_one() {
    let kit = Kit::new();
    for (analyzer, mode, source) in [
        (false, "live", "Positions"),
        (true, "analyze", "Positions (sandbox)"),
        (false, "live", "Positions"),
    ] {
        kit.analyzer(analyzer);
        let answer = ask(&kit, "positions", json!({})).await;
        let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
        assert_eq!(
            (&answer.data["mode"], answer.source.as_str()),
            (&json!(mode), source)
        );
    }
}

/// A card in the chat of a bot that trades in the sandbox reads the sandbox
/// while OpenAlgo is Live, and the broker's account is not asked.
#[tokio::test]
async fn a_card_of_a_sandbox_bot_reads_the_sandbox() {
    for name in ["positions", "holdings", "order_book", "trade_book", "funds"] {
        let kit = Kit::new();
        for (paper, mode) in [(true, "analyze"), (false, "live")] {
            let bot = json!({"name": "Desk", "paper": paper});
            let answer = ask_in(&kit, bot, name).await;
            let answer = answer.unwrap_or_else(|r| panic!("{}: {:?}", name, r));
            assert_eq!(answer.data["mode"], mode, "{}", name);
            let says_so = answer.source.ends_with(" (sandbox)");
            assert_eq!(says_so, paper, "{}: {}", name, answer.source);
            assert_eq!(kit.account_calls().is_empty(), paper, "{}", name);
        }
    }
}

/// A card reads nothing its chat's bot may not read itself.
#[tokio::test]
async fn a_card_reads_only_with_its_bots_tools() {
    let kit = Kit::new();
    let bot = json!({"name": "Desk", "toolkits": ["market"]});
    let refused = refusal(ask_in(&kit, bot, "positions").await);
    assert_eq!((refused.status, refused.state.as_str()), (403, "off"));
    assert_eq!(
        refused.message,
        "Desk has its account tools off, so this card cannot read positions."
    );
    assert!(kit.account_calls().is_empty());
}

fn bar(timestamp: i64, close: f64) -> Candle {
    Candle {
        timestamp,
        open: close,
        high: close,
        low: close,
        close,
        volume: 1,
        oi: 0,
    }
}

/// The trend line's reference is the previous session's close, as on the
/// price chart: 1,499.50 from the daily candle, not the last five-minute
/// bar's 1,504.
#[tokio::test]
async fn a_trend_line_knows_the_previous_close() {
    let kit = Kit::new();
    {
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
    }
    let args = json!({"symbol": "INFY", "exchange": "NSE", "interval": "5m", "start_date": "2026-10-02", "end_date": "2026-10-09", "sessions": 1});
    let answer = ask(&kit, "history", args).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Candles INFY 5m");
    assert_eq!(answer.data["candles"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer.data["reference_close"], 1499.5);
    assert_eq!(answer.data["reference_source"], "previous_close");
}

/// NIFTY at 24,510 and the 27OCT26 strikes around it, without an open
/// interest for the 24,500 put: the broker sent no quote for it.
fn chain_with_a_gap(kit: &Kit) {
    let quote = |symbol: &str, exchange: &str, ltp: f64, oi: i64| Quote {
        symbol: symbol.into(),
        exchange: exchange.into(),
        ltp,
        oi,
        ..Default::default()
    };
    kit.mock.set_quote(quote("NIFTY", "NSE_INDEX", 24510.0, 0));
    for (symbol, oi) in [
        ("NIFTY27OCT2624400CE", 1200),
        ("NIFTY27OCT2624400PE", 3000),
        ("NIFTY27OCT2624500CE", 0),
        ("NIFTY27OCT2624600CE", 900),
        ("NIFTY27OCT2624600PE", 750),
    ] {
        kit.mock.set_quote(quote(symbol, "NFO", 100.0, oi));
    }
}

#[tokio::test]
async fn open_interest_by_strike_keeps_a_gap_apart_from_a_zero() {
    let kit = Kit::new();
    chain_with_a_gap(&kit);
    let args = json!({"underlying": "NIFTY", "exchange": "NSE_INDEX", "expiry_date": "27-OCT-26", "strike_count": 1});
    let answer = ask(&kit, "oi_by_strike", args.clone()).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Open interest NIFTY 27-OCT-26");
    assert_eq!(
        answer.data,
        json!({
            "underlying": "NIFTY",
            "expiry_date": "27OCT26",
            "atm_strike": 24500.0,
            "spot": 24510,
            "rows": [
                {"strike": 24400.0, "call_oi": 1200, "put_oi": 3000},
                {"strike": 24500.0, "call_oi": 0, "put_oi": null},
                {"strike": 24600.0, "call_oi": 900, "put_oi": 750},
            ],
            "notices": ["The broker sent no open interest for 1 of 6 options. A missing value is not zero: no total, put-call ratio or highest strike can be worked out over this chain."],
        })
    );
    let chain = ask(&kit, "option_chain", args).await;
    let chain = chain.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(chain.source, "Option chain NIFTY 27-OCT-26");
    assert_eq!(chain.data["chain"][1]["pe"]["oi"], Value::Null);
    assert_eq!(chain.data["chain"][0]["ce"]["ltp"], 100);
}

/// A bought call at 120 and 125 and a bought put at 80 and 70, in the two
/// candles both printed: 200, then 195. The call's third candle has no put
/// beside it and is left out.
#[tokio::test]
async fn a_combined_premium_is_its_legs_added_where_both_traded() {
    let kit = Kit::new();
    let (first, second, third) = (1_791_517_500, 1_791_517_800, 1_791_518_100);
    {
        let mut answers = kit.mock.history_by_symbol.lock();
        answers.insert(
            "NIFTY27OCT2624500CE".into(),
            vec![bar(first, 120.0), bar(second, 125.0), bar(third, 130.0)],
        );
        answers.insert(
            "NIFTY27OCT2624500PE".into(),
            vec![bar(first, 80.0), bar(second, 70.0)],
        );
    }
    let leg = |symbol: &str| json!({"symbol": symbol, "exchange": "NFO", "side": "BUY", "lots": 1});
    let args = json!({
        "underlying": "NIFTY",
        "interval": "5m",
        "legs": [leg("NIFTY27OCT2624500CE"), leg("NIFTY27OCT2624500PE")],
    });
    let answer = ask(&kit, "combined_premium", args).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Combined premium NIFTY");
    assert_eq!(
        answer.data["rows"],
        json!([{"time": first, "value": 200.0}, {"time": second, "value": 195.0}])
    );
    assert_eq!(answer.data["last"], 195.0);
    assert_eq!(answer.data["interval"], "5m");
    assert_eq!(answer.data["value_label"], "Combined premium");
    let said = answer.data["notices"].to_string();
    assert!(
        said.contains("NIFTY27OCT2624500CE printed 3 candles, 1 of which had no matching candle"),
        "{}",
        said
    );
}

/// A premium with no candles is no data, never an empty chart.
#[tokio::test]
async fn a_premium_nothing_was_drawn_of_is_no_data() {
    let kit = Kit::new();
    *kit.mock.history.lock() = Some(Ok(Vec::new()));
    let args = json!({"interval": "5m", "legs": [{"symbol": "NIFTY27OCT2624500CE", "exchange": "NFO", "side": "BUY", "lots": 1}]});
    let refused = refusal(ask(&kit, "combined_premium", args).await);
    assert_eq!((refused.status, refused.state), (422, RefusedState::NoData));
}

#[tokio::test]
async fn todays_trades_are_read_from_the_account() {
    let kit = Kit::new();
    *kit.mock.trade_book.lock() = Some(Ok(vec![Trade {
        order_tag: None,
        order_id: "1".into(),
        trade_id: "T1".into(),
        symbol: "INFY".into(),
        exchange: "NSE".into(),
        product: "CNC".into(),
        side: "BUY".into(),
        quantity: 10,
        traded: Traded::Fill(10),
        average_price: 1500.25,
        trade_value: 15002.5,
        timestamp: "2026-10-09 09:30:00".into(),
    }]));
    let answer = ask(&kit, "trade_book", json!({})).await;
    let answer = answer.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(answer.source, "Trade book");
    assert_eq!(
        (&answer.data["mode"], &answer.data["count"]),
        (&json!("live"), &json!(1))
    );
    let trade = &answer.data["trades"][0];
    assert_eq!(
        (&trade["symbol"], &trade["action"]),
        (&json!("INFY"), &json!("BUY"))
    );
    assert_eq!(trade["average_price"], 1500.25);
}

/// What a control of a view offers: expiries, candle sizes, instruments.
#[tokio::test]
async fn the_choices_of_a_view_are_read_like_its_figures() {
    let kit = Kit::new();
    let options = json!({"symbol": "NIFTY", "exchange": "NFO", "instrument_type": "options"});
    let expiries = ask(&kit, "expiries", options).await;
    let expiries = expiries.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(expiries.source, "Expiries NIFTY");
    assert_eq!(expiries.data["count"], 2);
    let sizes = ask(&kit, "intervals", json!({})).await;
    let sizes = sizes.unwrap_or_else(|r| panic!("{:?}", r));
    assert!(sizes.data["intervals"].is_object());
    let found = ask(&kit, "symbol_search", json!({"query": "INFY"})).await;
    let found = found.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(found.source, "Symbol search INFY");
    assert_eq!(found.data["matches"][0]["symbol"], "INFY");
}

/// Every entry names a tool its toolkit has, and none of them is a tool that
/// changes something or waits for the trader's approval, not even sometimes.
#[tokio::test]
async fn every_read_names_a_tool_that_only_reads() {
    let kit = Kit::new();
    let ctx = kit.ctx(crate::agent::contract::tool::Surface::Chat);
    for view in &VIEWS {
        let tools = (view.group.build)(&ctx);
        let tool = tools.iter().find(|t| t.spec().name == view.tool);
        let tool = tool.unwrap_or_else(|| panic!("{} names no tool", view.name));
        let asks = tool.spec().needs_approval || tool.may_ask();
        assert!(!asks && !tool.changes(&Map::new()), "{}", view.name);
    }
}

/// A market component of a view gets the card its tool draws in an answer.
#[tokio::test]
async fn a_market_component_gets_the_card_its_tool_draws() {
    let kit = Kit::new();
    kit.mock.set_quote(Quote {
        symbol: "INFY".into(),
        exchange: "NSE".into(),
        ltp: 1520.5,
        close: 1510.0,
        ..Default::default()
    });
    let args = json!({"symbols": [{"symbol": "INFY", "exchange": "NSE"}], "mode": "Quote"});
    let card = ask(&kit, "live_quotes", args).await;
    let card = card.unwrap_or_else(|r| panic!("{:?}", r));
    assert_eq!(card.data["kind"], "live_quotes");
    assert!(card.data["spec"].to_string().contains("INFY"));
    assert!(card.data["title"].is_string() && card.data["source"].is_string());
}

/// The payoff of the trader's own legs reads the position book, which a bot
/// without the account tools may not; legs that are named do not.
#[tokio::test]
async fn a_payoff_of_open_positions_needs_the_account_tools() {
    let kit = Kit::new();
    let bot = json!({"name": "Desk", "toolkits": ["option_viz"]});
    let refused = refusal(ask_in(&kit, bot, "payoff").await);
    assert_eq!((refused.status, refused.state.as_str()), (403, "off"));
    assert_eq!(
        refused.message,
        "Desk has its account tools off, so this view cannot read payoff from the account."
    );
    assert!(kit.account_calls().is_empty());
}

/// Nothing that writes can be named, nobody else's chat can be read, and a
/// broker's failure is told in the trader's words.
#[tokio::test]
async fn a_read_outside_the_registry_or_the_chat_is_refused() {
    let kit = Kit::new();
    for name in [
        "place_order",
        "get_quote",
        "get_tradebook",
        "live_quote",
        "",
        "mcp:x",
        "mcp:/y",
        "mcp:X/y",
        "mcp:x/y/z",
        "mcp:x/../y",
        "MCP:x/y",
    ] {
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
    let expiries = view("expiries").unwrap_or_else(|| panic!("no expiries"));
    let kind = |kind: &str| json!({"symbol": "NIFTY", "exchange": "NFO", "instrument_type": kind});
    assert!(expiries.checked_args(Some(&kind("futures"))).is_ok());
    assert_eq!(
        expiries
            .checked_args(Some(&kind("stocks")))
            .map_err(|r| r.message),
        Err("Expiries: instrument_type must be one of options, futures.".into())
    );
    let chain = view("option_chain").unwrap_or_else(|| panic!("no option_chain"));
    let greeks = |on: Value| json!({"underlying": "NIFTY", "exchange": "NSE_INDEX", "expiry_date": "27-OCT-26", "with_greeks": on});
    assert!(chain.checked_args(Some(&greeks(json!(true)))).is_ok());
    assert!(chain.checked_args(Some(&greeks(json!("yes")))).is_err());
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
