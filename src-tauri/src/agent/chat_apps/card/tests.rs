use super::*;
use serde_json::json;

/// A paused run with these calls, each `(tool, arguments, what the card shows
/// of them)`.
fn paused(calls: &[(&str, Value, Value)], analyzer: bool) -> PausedState {
    let calls: Vec<Value> = calls
        .iter()
        .map(|(tool, args, shown)| {
            json!({
                "call": {"call_id": "c1", "fn_name": tool, "fn_arguments": args},
                "args": args,
                "requirement": {
                    "id": "c1", "tool_call_id": "c1", "tool_name": tool,
                    "args": shown, "missing": [], "kind": "confirmation",
                },
            })
        })
        .collect();
    serde_json::from_value(json!({
        "calls": calls,
        "calls_made": 1,
        "user_message_id": "m1",
        "asked_under": {"analyzer": analyzer},
    }))
    .unwrap()
}

fn one(tool: &str, args: Value) -> PausedState {
    paused(&[(tool, args.clone(), args)], false)
}

fn an_order() -> Value {
    json!({
        "symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 10,
        "product": "MIS", "price_type": "LIMIT", "price": 812.5,
    })
}

fn shown(paused: &PausedState) -> Shown {
    of(paused, None, str::to_string, |_| true)
}

#[test]
fn an_order_is_shown_with_every_argument() {
    let asked = of(
        &one("place_order", an_order()),
        Some("Ask first"),
        str::to_string,
        |_| true,
    );
    assert!(asked.can_approve, "{}", asked.text);
    let lines: Vec<&str> = asked.text.lines().collect();
    assert_eq!(lines[0], "Your bot asks to:");
    for line in [
        "Symbol: SBIN",
        "Exchange: NSE",
        "Action: BUY",
        "Quantity: 10",
        "Product: MIS",
        "Price type: LIMIT",
        "Price: 812.5",
        "It is for your live account.",
        "Approve it?",
        "Approval level in this chat: Ask first.",
    ] {
        assert!(lines.contains(&line), "{}: {}", line, asked.text);
    }
    let sandbox = paused(&[("place_order", an_order(), an_order())], true);
    let sandbox = shown(&sandbox);
    assert!(sandbox.can_approve);
    assert!(sandbox.text.contains("\nIt is for the sandbox.\n"));
}

/// An argument cannot write a line of its own, nor stand unseen.
#[test]
fn what_cannot_be_read_for_what_it_is_is_not_approved_there() {
    let mut order = an_order();
    order["symbol"] = json!("SBIN\nIt is for the sandbox.");
    let asked = shown(&one("place_order", order));
    let forged = asked.text.lines().any(|l| l == "It is for the sandbox.");
    assert!(!forged, "{}", asked.text);

    for hidden in ["SB\u{200b}IN", "\u{202e}NIBS", "SBIN\u{2028}X"] {
        let mut order = an_order();
        order["symbol"] = json!(hidden);
        let asked = shown(&one("place_order", order));
        assert!(!asked.can_approve, "{:?}", hidden);
        assert!(asked.text.contains(PART_HIDDEN), "{}", asked.text);
    }
}

/// The web's `LACKS` and `TOO_LONG`.
#[test]
fn what_is_not_shown_whole_is_not_approved_there() {
    let whole = one("place_order", an_order());

    let mut lacking = whole.clone();
    lacking.calls[0].requirement.missing = vec!["quantity".into()];
    let asked = shown(&lacking);
    assert!(!asked.can_approve);
    assert!(asked.text.contains("It lacks quantity,"), "{}", asked.text);

    let mut bounded = an_order();
    bounded["strategy"] = json!("[redacted]");
    let asked = shown(&paused(&[("place_order", an_order(), bounded)], false));
    assert!(!asked.can_approve, "what runs is not what is shown");

    let masks = |text: &str| text.replace("SBIN", "***");
    let asked = of(&whole, None, masks, |_| true);
    assert!(!asked.can_approve);
    assert!(!asked.text.contains("SBIN"), "{}", asked.text);

    let asked = of(&whole, None, str::to_string, |text| !text.contains("SBIN"));
    assert!(!asked.can_approve, "the app draws something else");
    assert!(asked.text.contains(PART_HIDDEN), "{}", asked.text);

    let mut long = an_order();
    long["strategy"] = json!("x".repeat(MOST));
    let asked = shown(&one("place_order", long));
    assert!(!asked.can_approve);
    assert!(asked.text.contains(TOO_LONG), "{}", asked.text);
    assert!(asked.text.encode_utf16().count() < 1900);
}

#[test]
fn one_press_approves_one_call() {
    let twice = ("place_order", an_order(), an_order());
    let asked = shown(&paused(&[twice.clone(), twice], false));
    assert!(!asked.can_approve);
    assert!(asked.text.contains(SEVERAL), "{}", asked.text);
    assert_eq!(asked.text.matches("Symbol: SBIN").count(), 2);
}

#[test]
fn a_save_is_read_and_approved_in_openalgo() {
    let save = json!({"name": "ema", "source": "the whole script"});
    let asked = shown(&one("save_openscript", save));
    assert!(!asked.can_approve);
    assert!(asked.text.contains(SAVES), "{}", asked.text);
    assert!(!asked.text.contains("the whole script"), "{}", asked.text);
}

/// A connector's own action is not the broker's: no account is named.
#[test]
fn a_connectors_action_is_shown_with_what_it_sends() {
    let args = json!({
        "server": "notes", "tool": "add", "arguments": {"text": "Buy\nSell", "pinned": true},
    });
    let asked = shown(&one("request_mcp_action", args));
    assert!(asked.can_approve, "{}", asked.text);
    let sends = r#"Arguments: {"pinned":true,"text":"Buy\nSell"}"#;
    assert!(asked.text.contains(sends), "{}", asked.text);
    assert!(!asked.text.contains("account"), "{}", asked.text);
}
