//! Flows over the sandbox, whose crypto sizes can be fractions of a coin
//! (web `test/test_sandbox_fractional_quantities.py`, openalgo#2908).

use crate::flow::contract::client::FlowClient;
use crate::flow::nodes::order_testing::{message, placed, Run};
use serde_json::{json, Value};

const COIN: &str = "LEDGERCENTUSDFUT";

/// A run in analyzer mode when `sandbox`, else live.
fn run_in(sandbox: bool) -> Run {
    let run = Run::new();
    if sandbox {
        run.client.set_sandbox();
    }
    run
}

fn node(extra: Value) -> Value {
    let mut data =
        json!({"symbol": COIN, "exchange": "CRYPTO", "action": "BUY", "product": "NRML"});
    for (key, value) in extra.as_object().unwrap() {
        data[key] = value.clone();
    }
    data
}

/// The position book of the sandbox, or a live one.
fn book(sandbox: bool) -> Value {
    let mut book = json!({"status": "success", "data": [
        {"symbol": COIN, "exchange": "CRYPTO", "product": "NRML", "quantity": 0.5}]});
    if sandbox {
        book["mode"] = json!("analyze");
    }
    book
}

/// Web test_a_position_check_in_a_flow_sees_a_sandbox_fraction.
#[tokio::test]
async fn a_position_check_sees_a_sandbox_fraction() {
    for (condition, threshold, in_sandbox, live) in [
        ("exists", 0.0, true, false),
        ("not_exists", 0.0, false, true),
        ("quantity_above", 0.4, true, false),
        ("quantity_below", 0.4, false, true),
    ] {
        for (sandbox, expected) in [(true, in_sandbox), (false, live)] {
            let run = run_in(sandbox);
            run.reply("positionbook", book(sandbox));
            let data = node(json!({"condition": condition, "threshold": threshold}));
            let found = run.node("positionCheck", data).await;
            assert_eq!(
                found.value().unwrap()["condition"],
                json!(expected),
                "{condition} {sandbox}"
            );
        }
    }
}

/// Web test_the_flow_client_says_which_positions_are_the_sandbox_ones.
#[tokio::test]
async fn the_client_says_which_positions_are_the_sandbox_ones() {
    let run = Run::new();
    run.reply("positionbook", book(true))
        .reply("positionbook", book(false));
    let read = || run.client.get_open_position(COIN, "CRYPTO", Some("NRML"));
    assert_eq!(
        read().await,
        json!({"status": "success", "quantity": 0.5, "pnl": 0, "mode": "analyze"})
    );
    assert_eq!(
        read().await,
        json!({"status": "success", "quantity": 0.5, "pnl": 0})
    );
}

/// Web test_a_flow_never_turns_a_sandbox_target_of_a_fraction_into_another_one.
#[tokio::test]
async fn a_sandbox_target_of_a_fraction_is_never_turned_into_another_one() {
    for (target, cut) in [(0.5, 0), (-0.5, 0), (1.5, 1)] {
        let data = node(json!({"quantity": 0, "positionSize": target}));
        let run = run_in(true);
        let refused = run.node("smartOrder", data.clone()).await;
        assert!(refused.is_error() && run.calls().is_empty(), "{target}");
        assert!(
            message(&refused).contains("positionSize must be a whole number in a flow"),
            "{refused:?}"
        );

        let run = run_in(false);
        run.reply("placesmartorder", placed());
        assert!(!run.node("smartOrder", data).await.is_error());
        assert_eq!(run.only_call().payload["position_size"], json!(cut));
    }
}

/// Web test_a_flow_order_for_a_fraction_is_refused_in_the_sandbox_and_unchanged_live.
#[tokio::test]
async fn an_order_for_a_fraction_is_refused_in_the_sandbox_and_unchanged_live() {
    let basket = json!({"orders": format!("{COIN},CRYPTO,BUY,1.5"), "product": "NRML"});
    let steps = [
        ("placeOrder", "placeorder", node(json!({"quantity": 1.5}))),
        (
            "modifyOrder",
            "modifyorder",
            json!({"orderId": "1", "newQuantity": "1.5"}),
        ),
        ("basketOrder", "basketorder", basket),
        (
            "splitOrder",
            "splitorder",
            node(json!({"quantity": 1.5, "splitSize": 1})),
        ),
    ];
    for (kind, endpoint, data) in steps {
        for sandbox in [true, false] {
            let run = run_in(sandbox);
            run.reply("orderstatus", resting(sandbox))
                .reply(endpoint, placed());
            let result = run.node(kind, data.clone()).await;
            let sent = run.client.calls_to(endpoint);
            if sandbox {
                assert!(result.is_error() && sent.is_empty(), "{kind}: {result:?}");
                assert!(message(&result).contains("whole number"), "{result:?}");
                continue;
            }
            assert!(!result.is_error(), "{kind}: {result:?}");
            let order = sent[0].payload.get("orders").map(|rows| rows[0].clone());
            let order = order.unwrap_or_else(|| Value::Object(sent[0].payload.clone()));
            assert_eq!(order["quantity"], json!(1), "{kind}");
        }
    }
}

/// An order of 0.5, as the status of an order reports it.
fn resting(sandbox: bool) -> Value {
    let mut status = json!({"status": "success", "data": {"orderid": "1", "symbol": COIN,
        "exchange": "CRYPTO", "action": "BUY", "product": "NRML", "pricetype": "LIMIT",
        "quantity": 0.5, "price": 90.0, "trigger_price": 0.0}});
    if sandbox {
        status["mode"] = json!("analyze");
    }
    status
}

/// Web test_a_flow_that_only_moves_the_price_keeps_a_sandbox_fraction.
#[tokio::test]
async fn moving_only_the_price_keeps_a_sandbox_fraction() {
    for sandbox in [true, false] {
        let run = run_in(sandbox);
        run.reply("orderstatus", resting(sandbox))
            .reply("modifyorder", placed());
        let data = json!({"orderId": "1", "newPrice": "91"});
        let result = run.node("modifyOrder", data).await;
        let sent = run.client.calls_to("modifyorder");
        if sandbox {
            assert_eq!(sent[0].payload["quantity"], json!(0.5));
        } else {
            assert!(result.is_error() && sent.is_empty(), "{result:?}");
        }
    }
}

/// Web test_an_indian_flow_order_is_cut_as_before_in_both_modes.
#[tokio::test]
async fn an_indian_order_is_cut_as_before_in_both_modes() {
    for sandbox in [true, false] {
        let run = run_in(sandbox);
        run.reply("placesmartorder", placed());
        let data = json!({"symbol": "RELIANCE", "exchange": "NSE", "quantity": 10.5,
            "positionSize": 7.5});
        run.node("smartOrder", data).await;
        let sent = run.only_call().payload;
        assert_eq!(
            (&sent["quantity"], &sent["position_size"]),
            (&json!(10), &json!(7))
        );
    }
}
