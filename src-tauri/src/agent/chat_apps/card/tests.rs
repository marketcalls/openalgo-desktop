use super::position::Saw;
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

/// With a position, where its order is sized from one.
fn shown(paused: &PausedState) -> Shown {
    let position = Position {
        words: None,
        saw: position::is_sized_from_it(paused).then(a_position),
    };
    of(paused, &position, None, str::to_string, |_| true)
}

fn a_position() -> Saw {
    Saw {
        order: "the order".into(),
        held: 100.into(),
    }
}

#[test]
fn an_order_is_shown_with_every_argument() {
    let asked = of(
        &one("place_order", an_order()),
        &Position::default(),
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
    let none = Position::default();
    let asked = of(&whole, &none, None, masks, |_| true);
    assert!(!asked.can_approve);
    assert!(!asked.text.contains("SBIN"), "{}", asked.text);

    let draws = |text: &str| !text.contains("SBIN");
    let asked = of(&whole, &none, None, str::to_string, draws);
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

/// Only one exact order is approved from a phone: everything else a run can
/// wait for, known today or not, is read and approved in OpenAlgo.
#[test]
fn what_is_no_order_is_approved_in_openalgo() {
    let save = json!({"name": "ema", "source": "the whole text"});
    let request = json!({
        "server": "notes", "tool": "add", "arguments": {"text": "the whole text"},
    });
    let order = an_order();
    for (tool, args) in [
        ("save_openscript", save),
        ("request_mcp_action", request),
        (
            "routine_resume",
            json!({"routine": 7, "task": "the whole text"}),
        ),
        (
            "routine_code",
            json!({"routine": 7, "code": "the whole text", "name": "Cross"}),
        ),
        ("routine_manage", order.clone()),
        ("a_tool_of_tomorrow", order.clone()),
        ("place_order ", order.clone()),
        ("", order),
    ] {
        let asked = one(tool, args);
        assert!(!is_one_order(&asked), "{}", tool);
        let asked = shown(&asked);
        assert!(!asked.can_approve, "{}", tool);
        assert!(asked.text.contains(READ_THERE), "{}", asked.text);
        for inside in ["the whole text", "Symbol: SBIN", "account"] {
            assert!(!asked.text.contains(inside), "{}", asked.text);
        }
    }
    assert!(!is_one_order(&paused(&[], false)));
}

/// What runs is what is asked about: a card that names another tool is none.
#[test]
fn a_card_with_another_name_is_no_order() {
    let mut asked = one("a_tool_of_tomorrow", an_order());
    asked.calls[0].requirement.tool_name = "place_order".into();
    assert!(!is_one_order(&asked));
    assert!(!shown(&asked).can_approve);
}

/// A smart order is one exact order only with the position it starts from,
/// which is part of what is shown.
#[test]
fn a_smart_order_is_approved_there_only_with_its_position() {
    let asked = one("place_smart_order", an_order());
    let words = "You hold 100. This sends: Sell 100.";
    for (saw, can_approve) in [(Some(a_position()), true), (None, false)] {
        let position = Position {
            words: Some(words.into()),
            saw,
        };
        let shown = of(&asked, &position, None, str::to_string, |_| true);
        assert!(shown.text.lines().any(|l| l == words), "{}", shown.text);
        assert_eq!(shown.can_approve, can_approve, "{}", shown.text);
        assert_eq!(shown.text.contains(NOT_SIZED), !can_approve);

        let masks = |text: &str| text.replace("You hold 100", "***");
        let hidden = of(&asked, &position, None, masks, |_| true);
        assert!(!hidden.can_approve, "what is held is part of it");
    }
}

/// Cancelling or closing all of them is for whatever there is when it runs,
/// which no message can show.
#[test]
fn an_order_names_what_it_is_for() {
    let close = json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"});
    for (tool, args, one_order) in [
        ("place_order", an_order(), true),
        ("place_smart_order", an_order(), true),
        (
            "modify_order",
            json!({"order_id": "26010200001", "quantity": 5}),
            true,
        ),
        ("cancel_order", json!({"order_id": "26010200001"}), true),
        ("cancel_order", json!({"order_id": " "}), false),
        ("close_position", close, true),
        ("close_position", json!({}), false),
        ("cancel_all_orders", json!({}), false),
        ("close_all_positions", json!({}), false),
    ] {
        let asked = one(tool, args);
        assert_eq!(is_one_order(&asked), one_order, "{}", tool);
        let asked = shown(&asked);
        assert_eq!(asked.can_approve, one_order, "{}: {}", tool, asked.text);
        assert_eq!(asked.text.contains(FOR_ALL), !one_order, "{}", asked.text);
    }
}
