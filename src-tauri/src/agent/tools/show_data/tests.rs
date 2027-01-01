//! `show_data` on a run's own reads: what it draws, what it tells the
//! model, and what it refuses. Which view a read gets is held in
//! `agent::data::shapes::tests`.

use super::*;
use crate::agent::contract::frames::Frame;
use crate::agent::contract::tool::Surface;
use crate::agent::contract::viz::{MAX_TURN_CHARTS, MAX_TURN_VIEWS};
use crate::agent::tools::testkit::{body, Kit};

/// Keep `payload` as the answer of `tool`, as a run does; its label.
fn keep(ctx: &ToolCtx, tool: &str, arguments: Value, payload: &Value) -> String {
    let block = wrap_tool_result(tool, &payload.to_string(), &[]);
    let arguments = arguments.as_object().cloned().unwrap_or_default();
    ctx.results.stamp(tool, block, &arguments);
    ctx.results
        .all()
        .last()
        .map(|k| k.label.clone())
        .unwrap_or_default()
}

fn quotes() -> Value {
    json!({"results": [
        {"symbol": "INFY", "exchange": "NSE", "ltp": 1520.5},
        {"symbol": "TCS", "exchange": "NSE", "ltp": 4088.0},
        {"symbol": "SBIN", "exchange": "NSE", "ltp": 812.25},
        {"symbol": "ITC", "exchange": "NSE", "ltp": 455.2},
        {"symbol": "LT", "exchange": "NSE", "ltp": 3600.0},
    ]})
}

/// The tool itself on `asked`, as a caller that skipped the guard would
/// reach it: the guard refuses most wrong arguments first.
async fn refused(ctx: &ToolCtx, asked: &Value) -> String {
    let tools = build(ctx);
    let [tool] = &tools[..] else {
        panic!("no show_data")
    };
    let given = asked.as_object().cloned().unwrap_or_default();
    let told = tool.call(ctx, given).await;
    assert!(!told.is_ok(), "{}", told.text());
    told.text().to_string()
}

/// The one view drawn: its title, its source line and its payload.
fn view(ctx: &ToolCtx) -> (String, String, Value) {
    match ctx.viz.drain().pop() {
        Some(Frame::Viz {
            kind,
            spec,
            title,
            source,
        }) => {
            assert_eq!(kind, DATA_VIEW_KIND);
            (title, source, Value::Object(spec))
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_kept_read_is_drawn_from_its_own_figures() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let label = keep(&ctx, "get_quotes", json!({}), &quotes());
    assert_eq!(label, "r1-kqd");
    let asked = json!({"shape": "ranking", "source": label, "title": "  Dearest \n shares "});
    let told = kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await;
    assert_eq!(
        body(&told),
        json!({
            "drawn": "rank_bars", "shape": "ranking", "from": "r1-kqd (get_quotes get_quotes)",
            "next": "Say what it shows in a line or two; the view carries the figures.",
        })
    );
    let (title, source, spec) = view(&ctx);
    assert_eq!(title, "Dearest shares");
    assert_eq!(source, "Data: r1-kqd (get_quotes get_quotes)");
    assert_eq!(
        (&spec["view"], &spec["asked"], &spec["reason"]),
        (&json!("rank_bars"), &json!("ranking"), &Value::Null)
    );
    assert_eq!(
        spec["chart"]["values"],
        json!([4088.0, 3600.0, 1520.5, 812.25, 455.2])
    );
    assert_eq!(spec["chart"]["labels"][0], "TCS");
}

/// The last day of a history still runs at 10:00 IST on a trading Friday,
/// by the app's own market calendar.
#[tokio::test]
async fn a_history_says_its_last_day_is_still_running() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let days = json!({"data": [
        {"timestamp": "2026-10-07", "close": 100.0},
        {"timestamp": "2026-10-08", "close": 102.0},
        {"timestamp": "2026-10-09", "close": 101.5},
    ]});
    let asked = json!({"symbol": "INFY", "exchange": "NSE", "interval": "D"});
    let label = keep(&ctx, "get_history", asked, &days);
    let draw = json!({"shape": "auto", "source": [label]});
    let told = kit.call_in(&GROUP, &ctx, SHOW_TOOL, draw).await;
    assert_eq!(body(&told)["from"], "r1-kqd (get_history INFY)");
    let (_, _, spec) = view(&ctx);
    assert_eq!(
        (&spec["shape"], &spec["asked"]),
        (&json!("series"), &json!("auto"))
    );
    assert_eq!(spec["chart"]["forecast_from"], "2026-10-09");
    assert_eq!(
        spec["chart"]["notes"],
        json!(["Today's session is still in progress, so it is drawn dashed."])
    );
}

#[tokio::test]
async fn a_read_that_does_not_fit_is_a_table_that_says_why() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let orders = json!({"orders": [{"orderid": "1", "price": "10.50", "quantity": "5"}]});
    let label = keep(&ctx, "get_orderbook", json!({}), &orders);
    let asked = json!({"shape": "ranking", "source": label});
    let told = body(&kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await);
    assert_eq!(told["drawn"], "table");
    assert_eq!(
        told["table_because"],
        "it does not fit a ranking: a ranking needs at least two rows"
    );
    let (_, _, spec) = view(&ctx);
    assert_eq!(spec["chart"], Value::Null);
    assert_eq!(spec["reason"], told["table_because"]);
    assert_eq!(spec["table"]["rows"], json!([["1", 10.5, 5.0]]));
}

/// A read that did not bring every row is not ranked as if it had, and its
/// view says what is missing.
#[tokio::test]
async fn a_read_that_left_rows_out_is_not_ranked_and_says_so() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let mut read = quotes();
    read["rows_omitted"] = json!(172);
    let label = keep(&ctx, "get_quotes", json!({}), &read);
    let asked = json!({"shape": "ranking", "source": label});
    let told = body(&kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await);
    assert_eq!(told["drawn"], "table");
    let why = told["table_because"].as_str().unwrap_or_default();
    assert!(why.starts_with("the read left 172 rows out"), "{why}");
    let (_, _, spec) = view(&ctx);
    assert_eq!(spec["chart"], Value::Null);
    assert_eq!(spec["table"]["cut"], "the read left 172 rows out");
}

/// A connector's page is drawn without the server's name around it, and its
/// money names no currency it did not state.
#[tokio::test]
async fn a_connectors_page_is_drawn_by_its_content() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let page = json!({
        "server": "demo", "tool": "pe", "page": 1, "pages": 1,
        "content": {"columns": ["sector", "value"], "rows": [["Bank", 14.5], ["IT", 28.0]]},
    });
    let arguments = json!({"server": "demo", "tool": "pe"});
    let label = keep(&ctx, "call_mcp_tool", arguments.clone(), &page);
    let asked = json!({"shape": "values", "source": label});
    let told = body(&kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await);
    assert_eq!(told["from"], "r1-kqd (call_mcp_tool pe)");
    let (_, _, spec) = view(&ctx);
    assert_eq!(spec["chart"]["labels"], json!(["Bank", "IT"]));
    assert_eq!(
        (&spec["chart"]["format"], &spec["chart"]["currency"]),
        (&json!("money"), &Value::Null)
    );
    let prose = json!({"server": "demo", "tool": "pe", "content": "Margins held."});
    let label = keep(&ctx, "call_mcp_tool", arguments, &prose);
    let asked = json!({"shape": "auto", "source": label});
    let told = kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await;
    assert!(!told.is_ok());
    assert!(told.text().starts_with(
        "The 'source' argument is invalid: r2-kqd (call_mcp_tool) holds no rows to draw."
    ));
}

/// The list of tool calls hides a secret a read holds; so does a view.
#[tokio::test]
async fn a_view_hides_what_the_list_of_tool_calls_hides() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let key = ["a1b2c3d4e5", "f60718293a", "4b5c6d7e8f", "9012345678"].concat();
    let rows = json!([{"name": "one", "apikey": "short", "note": key, "pnl": 4.0}]);
    let label = keep(&ctx, "call_mcp_tool", json!({}), &rows);
    let asked = json!({"shape": "table", "source": label});
    kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await;
    let (_, _, spec) = view(&ctx);
    let shown = spec.to_string();
    assert!(!shown.contains(&key) && !shown.contains("short"), "{shown}");
    assert!(shown.contains("one") && shown.contains("4.0"), "{shown}");
}

#[tokio::test]
async fn what_it_cannot_draw_is_refused_with_what_to_send() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let none = refused(&ctx, &json!({"shape": "auto", "source": "r1-kqd"})).await;
    assert!(none.contains("Nothing was read this turn yet"), "{none}");
    keep(&ctx, "get_quotes", json!({"symbol": "INFY"}), &quotes());
    for (asked, says) in [
        (
            json!({"shape": "pie", "source": "r1-kqd"}),
            "'pie' is not a shape. Use one of: ranking, values, change,",
        ),
        (
            json!({"shape": "auto", "source": "r1-zzz"}),
            "r1-zzz is a result of an earlier turn or another chat",
        ),
        (
            json!({"shape": "auto", "source": "1520.5"}),
            "'1520.5' is not a result a tool read in this turn. Figures from a web page",
        ),
        (
            json!({"shape": "auto", "source": "r2-kqd"}),
            "This turn's results: r1-kqd (get_quotes INFY).",
        ),
        (
            json!({"shape": "auto", "source": []}),
            "it takes one result label or a list of 1 to 5.",
        ),
        (
            json!({"shape": "auto", "source": "r1-kqd", "options": {"price": 5}}),
            "price is not an option. Options name columns, never figures",
        ),
        (
            json!({"shape": "auto", "source": "r1-kqd", "options": {"value": 1520.5}}),
            "it must name one column of the result.",
        ),
        (
            json!({"shape": "auto", "source": "r1-kqd", "options": {"limit": 26}}),
            "it must be a whole number from 1 to 25.",
        ),
        (
            json!({"shape": "auto", "source": "r1-kqd", "options": {"sort": "up"}}),
            "it must be desc or asc.",
        ),
    ] {
        let told = refused(&ctx, &asked).await;
        assert!(told.contains(says), "{asked}: {told}");
    }
    let figures = json!({"shape": "auto", "source": "r1-kqd", "options": {"price": 5}});
    let guarded = kit.call_in(&GROUP, &ctx, SHOW_TOOL, figures).await;
    assert!(!guarded.is_ok(), "{}", guarded.text());
    assert!(ctx.viz.drain().is_empty());
}

/// Some models send a list as JSON text, and name a result twice.
#[tokio::test]
async fn a_list_sent_as_text_is_read_as_that_list() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    for symbol in ["INFY", "TCS"] {
        keep(
            &ctx,
            "get_quote",
            json!({"symbol": symbol}),
            &json!({"ltp": 10.0, "oi": 2}),
        );
    }
    let asked = json!({"shape": "compare", "source": "[\"r1-kqd\", \"r2-kqd\", \"r1-kqd\"]"});
    let told = body(&kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await);
    assert_eq!(
        told["from"],
        "r1-kqd (get_quote INFY), r2-kqd (get_quote TCS)"
    );
    let (_, _, spec) = view(&ctx);
    assert_eq!(spec["chart"]["labels"], json!(["INFY", "TCS"]));
}

/// Four views and no fifth, and four charts do not use up their room.
#[tokio::test]
async fn an_answer_has_room_for_four_views_beside_its_charts() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    for _ in 0..MAX_TURN_CHARTS {
        assert!(ctx.viz.emit("viz", "candles", Map::new(), "", ""));
    }
    let label = keep(&ctx, "get_quotes", json!({}), &quotes());
    let asked = json!({"shape": "auto", "source": label});
    for _ in 0..MAX_TURN_VIEWS {
        let told = kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked.clone()).await;
        assert_eq!(body(&told)["drawn"], "rank_bars");
    }
    let told = kit.call_in(&GROUP, &ctx, SHOW_TOOL, asked).await;
    assert!(told.is_ok());
    assert!(told.text().contains(
        "The view of r1-kqd (get_quotes get_quotes) is left out: an answer shows at most 4 views."
    ));
}
