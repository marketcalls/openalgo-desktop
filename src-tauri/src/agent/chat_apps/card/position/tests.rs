use super::*;

fn place(action: &str, quantity: i64) -> SmartDecision<Quantity> {
    SmartDecision::Place {
        action: action.into(),
        quantity: quantity.into(),
    }
}

/// The side and the size of what goes out, and what is held: neither is in the
/// order's own words.
#[test]
fn a_smart_order_says_what_is_held_and_what_it_sends() {
    for (held, sends, says) in [
        (
            100,
            place("SELL", 100),
            "You hold 100. This sends: Sell 100.",
        ),
        (
            -75,
            place("BUY", 80),
            "You are short 75. This sends: Buy 80.",
        ),
        (
            0,
            place("BUY", 5),
            "You hold none of it. This sends: Buy 5.",
        ),
    ] {
        let held = Quantity::from(held);
        let position = smart(held, sends, "the order".into());
        assert_eq!(position.words.as_deref(), Some(says));
        let saw = position.saw.unwrap();
        assert_eq!((saw.order.as_str(), saw.held), ("the order", held));
    }
}

#[test]
fn a_smart_order_with_nothing_to_send_is_held_to_nothing() {
    let none = SmartDecision::NoAction("Positions Already Matched. No Action needed.");
    let position = smart(5.into(), none, "the order".into());
    assert_eq!(position, only("You hold 5. Nothing would be sent.".into()));
}

#[test]
fn a_close_says_what_is_held_when_that_is_known() {
    for (held, says) in [
        (
            Some(100_i64),
            "You hold 100. This sells all that is held of it when it is sent.",
        ),
        (
            Some(-75),
            "You are short 75. This buys back all that is held of it when it is sent.",
        ),
        (Some(0), CLOSE_NOTHING),
        (None, CLOSE_NOT_READ),
    ] {
        assert_eq!(close(held.map(Quantity::from)), says);
    }
}
