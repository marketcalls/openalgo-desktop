//! A bot that trades in the sandbox while OpenAlgo is Live: each order tool
//! and each account read reaches the sandbox, in Auto and in Semi-Auto, and
//! the account's own safety rules still hold. And a bot whose account tools
//! are off, which its order tools tell nothing of the account.

use crate::agent_orders::{
    buy, call, held, modify, ran_in_the_sandbox, run, sbin_ltp, settings, target, trail,
};
use crate::api_v1_support::H;
use openalgo_desktop_lib::agent::contract::tool::ToolCtx;
use openalgo_desktop_lib::agent::safety::kill_switch;
use openalgo_desktop_lib::agent::tools::{account, orders};
use openalgo_desktop_lib::brokers::mock::MockCall;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use serde_json::{json, Map, Value};

/// A run of a bot that trades in the sandbox.
fn sandbox_run(h: &H, session: &str) -> ToolCtx {
    let mut ctx = run(h, session);
    ctx.scope.sandbox_only = true;
    ctx
}

/// What the broker was asked beyond prices.
fn account_calls(h: &H) -> Vec<MockCall> {
    h.mock
        .calls()
        .into_iter()
        .filter(|c| {
            !matches!(
                c,
                MockCall::Quote(_)
                    | MockCall::MultiQuotes(_)
                    | MockCall::Depth(_)
                    | MockCall::History(_)
            )
        })
        .collect()
}

/// The tool's answer, which has to come from the sandbox.
async fn in_sandbox(ctx: &ToolCtx, name: &str, args: Value) -> Value {
    let out = call(ctx, name, args).await;
    assert_eq!(
        (out["ok"].as_bool(), out["response"]["mode"].as_str()),
        (Some(true), Some("analyze")),
        "{}: {}",
        name,
        out
    );
    out
}

fn order_id(out: &Value) -> String {
    out["order_ids"][0].as_str().unwrap_or_default().to_string()
}

/// A limit buy that rests, `steps` paise-ticks under the price.
fn resting(h: &H, quantity: i64, steps: f64) -> Value {
    let price = (sbin_ltp(h) * 20.0).round() / 20.0 - steps * 0.05;
    json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": quantity,
        "product": "MIS", "price_type": "LIMIT", "price": (price * 20.0).round() / 20.0})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_order_tool_reaches_the_sandbox_and_never_the_broker() {
    for order_mode in ["auto", "semi_auto"] {
        let h = H::new().await;
        settings(
            &h,
            &[
                ("trading_enabled", "true"),
                ("allow_bulk_destructive", "true"),
                // The sandbox is what this rule asks for.
                ("require_analyzer_mode", "true"),
            ],
        );
        h.analyze(false);
        ApiKeyService::set_order_mode(&h.ctx, order_mode).unwrap();
        // The live account holds the same symbol: none of it may be read.
        held(&h, 500);
        let ctx = sandbox_run(&h, order_mode);

        in_sandbox(&ctx, "place_order", buy("SBIN")).await;
        let smart = in_sandbox(&ctx, "place_smart_order", target(5)).await;
        assert_eq!(smart["held_quantity"], 1, "the sandbox's position");
        in_sandbox(
            &ctx,
            "close_position",
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        )
        .await;
        let waiting = in_sandbox(&ctx, "place_order", resting(&h, 2, 20.0)).await;
        let id = order_id(&waiting);
        let mut change = modify("SBIN", 3, resting(&h, 1, 21.0)["price"].as_f64().unwrap());
        change["order_id"] = json!(id);
        in_sandbox(&ctx, "modify_order", change).await;
        in_sandbox(&ctx, "cancel_order", json!({"order_id": id})).await;
        in_sandbox(&ctx, "place_order", resting(&h, 4, 22.0)).await;
        in_sandbox(&ctx, "cancel_all_orders", json!({})).await;
        in_sandbox(&ctx, "place_order", buy("RELIANCE")).await;
        in_sandbox(&ctx, "close_all_positions", json!({})).await;

        assert_eq!(account_calls(&h), [], "{}", order_mode);
        let said = ran_in_the_sandbox(&h);
        assert!(
            said.len() >= 20 && said.iter().all(|paper| *paper == Some(true)),
            "{:?}",
            said
        );
        h.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_account_read_is_the_sandboxs_and_says_so() {
    let h = H::new().await;
    settings(&h, &[("trading_enabled", "true")]);
    h.analyze(false);
    held(&h, 500);
    let ctx = sandbox_run(&h, "reads");
    let placed = in_sandbox(&ctx, "place_order", buy("SBIN")).await;
    let tools = (account::GROUP.build)(&ctx);
    for (name, args) in [
        ("get_funds", json!({})),
        ("get_positions", json!({})),
        ("get_holdings", json!({})),
        ("get_orderbook", json!({})),
        ("get_tradebook", json!({})),
        (
            "get_open_position",
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        ),
        ("get_order_status", json!({"order_id": order_id(&placed)})),
    ] {
        let tool = tools.iter().find(|t| t.spec().name == name).unwrap();
        let args: Map<String, Value> = args.as_object().cloned().unwrap();
        let out = tool.call(&ctx, args).await;
        assert!(out.is_ok(), "{}: {}", name, out.text());
        assert!(
            out.text().contains("\"mode\":\"analyze\"")
                && out.text().contains("This bot trades in the sandbox"),
            "{}: {}",
            name,
            out.text()
        );
    }
    assert_eq!(account_calls(&h), []);
    h.shutdown().await;
}

/// The account's rules are not loosened by the destination.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_kill_switch_the_limits_and_the_trading_switch_hold_for_it() {
    let h = H::new().await;
    h.analyze(false);
    let ctx = sandbox_run(&h, "rules");
    let refused = |code: &'static str, out: Value| assert_eq!(out["code"], code, "{}", out);
    refused(
        "trading_disabled",
        call(&ctx, "place_order", buy("SBIN")).await,
    );
    settings(
        &h,
        &[("trading_enabled", "true"), ("max_order_quantity", "10")],
    );
    let mut big = buy("SBIN");
    big["quantity"] = json!(11);
    refused("quantity_exceeded", call(&ctx, "place_order", big).await);
    refused(
        "bulk_operation_not_allowed",
        call(&ctx, "close_all_positions", json!({})).await,
    );
    kill_switch::set(&h.ctx.data_dir.join(kill_switch::FILE_NAME), true).unwrap();
    refused("kill_switch", call(&ctx, "place_order", buy("SBIN")).await);
    assert_eq!(account_calls(&h), []);
    h.shutdown().await;
}

/// A bot whose account tools are off: its orders are checked against the
/// account as any other's, and their answers name neither the position nor
/// the funds. The audit keeps both for the trader.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_of_a_bot_without_the_account_tools_tells_it_nothing_of_the_account() {
    let h = H::new().await;
    settings(
        &h,
        &[
            ("trading_enabled", "true"),
            ("max_order_quantity", "100000"),
            ("max_order_value", "100000000"),
        ],
    );
    h.analyze(false);
    held(&h, 100);
    let mut ctx = run(&h, "no-account");
    ctx.scope.toolkits = Some(["market".to_string()].into());

    let smart = call(&ctx, "place_smart_order", target(150)).await;
    assert_eq!(smart["ok"], true, "{}", smart);
    assert_eq!(smart["order"]["quantity"], 50, "still sized from it");
    for left_out in ["held_quantity", "sends"] {
        assert!(smart.get(left_out).is_none(), "{}: {}", left_out, smart);
    }

    let dear = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "quantity": 50_000, "product": "MIS"});
    let refused = call(&ctx, "place_order", dear.clone()).await;
    assert_eq!(refused["code"], "insufficient_funds", "{}", refused);
    let required = refused["risk"]["details"]["required"].clone();
    assert_eq!(refused["risk"]["details"], json!({"required": required}));
    for told in [&refused["message"], &refused["risk"]["reason"]] {
        let told = told.as_str().unwrap();
        assert!(
            told.contains("the funds are not told here") && !told.contains("available"),
            "{}",
            told
        );
    }
    let text = refused.to_string();
    assert!(
        !text.contains("125000") && !text.contains("125,000"),
        "{}",
        text
    );
    let kept = trail(&h).await[0].to_string();
    assert!(kept.contains("125000.50"), "{}", kept);
    let own = call(&run(&h, "own"), "place_order", dear).await;
    assert_eq!(own["risk"]["details"]["available"], "125000.50", "{}", own);
    h.shutdown().await;
}

/// The card showed the trader one position and the account holds another:
/// nothing is sent, and the bot is not told the quantities.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_position_is_told_without_its_quantities() {
    let h = H::new().await;
    settings(&h, &[("trading_enabled", "true")]);
    h.analyze(false);
    held(&h, 100);
    let args = target(150).as_object().cloned().unwrap();
    orders::smart_order_preview(&h.ctx, "trader", Some("run-moved"), args).await;
    held(&h, 130);
    let mut ctx = run(&h, "moved");
    ctx.scope.toolkits = Some(["market".to_string()].into());
    let out = call(&ctx, "place_smart_order", target(150)).await;
    assert_eq!(
        out["message"],
        "Your position in SBIN changed since this was checked. Nothing was sent; ask again."
    );
    h.shutdown().await;
}
