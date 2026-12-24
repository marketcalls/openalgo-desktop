use super::*;
use crate::error::AppError;
use serde_json::json;

const TAG: &str = "oa0123456789abcdef";
const SIBLING: &str = "oafedcba9876543210";
const DETAILS: Standing = Standing::Tied(TiedBy::Details);

/// Seconds after 10:00:00 IST on 23 December 2026, when the order went out.
fn at(seconds: i64) -> DateTime<Utc> {
    row_time("23-12-2026 10:00:00").unwrap() + Duration::seconds(seconds)
}

/// The app has been running for an hour and just sent the order with [`TAG`],
/// a SELL of 10 at the market; its answer was lost.
fn one_lost() -> SentOrders {
    let sent = SentOrders::new(at(-3600));
    sent.sending(TAG, &payload(), at(0));
    sent
}

fn payload() -> Value {
    json!({
        "exchangeSegment": "NSECM", "exchangeInstrumentID": 3045, "productType": "MIS",
        "orderType": "MARKET", "orderSide": "SELL", "orderQuantity": 10,
        "limitPrice": 0.0, "stopPrice": 0.0, "orderUniqueIdentifier": TAG,
    })
}

/// That order in the book of a member that returns no tags, with `changes`.
fn row(id: u64, changes: Value) -> Value {
    let mut row = json!({
        "AppOrderID": id, "GeneratedBy": "TWSAPI", "ExchangeSegment": "NSECM",
        "ExchangeInstrumentID": "3045", "OrderSide": "Sell", "OrderType": "Market",
        "ProductType": "MIS", "OrderPrice": 0, "OrderStopPrice": 0, "OrderQuantity": 10,
        "CumulativeQuantity": 0, "OrderStatus": "New",
        "OrderGeneratedDateTime": "23-12-2026 10:00:01",
        "LastUpdateDateTime": "23-12-2026 10:00:01", "OrderUniqueIdentifier": "",
    });
    for (k, v) in changes.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

fn judged(sent: &SentOrders, rows: &[Value]) -> Vec<Standing> {
    let judged = sent.judge(&json!(rows), false, at(2));
    for (tag, standing) in &judged {
        if *standing == DETAILS {
            assert_eq!(
                tag.as_deref(),
                Some(TAG),
                "the row is named by the order's tag"
            );
        }
    }
    judged.into_iter().map(|(_, standing)| standing).collect()
}

/// What the row says for the lost order when it is the only one.
fn alone(changes: Value) -> Standing {
    judged(&one_lost(), &[row(1, changes)])[0]
}

#[test]
fn a_row_with_the_orders_own_tag_is_the_order_whatever_else_it_says() {
    for changes in [
        json!({}),
        json!({"OrderStatus": "Rejected"}),
        json!({"OrderQuantity": 5, "GeneratedBy": "TWS", "OrderGeneratedDateTime": ""}),
    ] {
        let mut mine = row(1, changes);
        mine["OrderUniqueIdentifier"] = json!(TAG);
        let judged = one_lost().judge(&json!([mine]), false, at(0));
        let tag = Some(TAG.to_string());
        assert_eq!(judged, [(tag, Standing::Tied(TiedBy::Tag))]);
    }
}

/// The reconciler found the order, and an equal one is lost within the
/// minute: the first row and the first order are no longer in doubt, so the
/// second order is found too.
#[test]
fn an_order_found_later_leaves_the_next_equal_one_findable() {
    let sent = one_lost();
    sent.sending(SIBLING, &payload(), at(10));
    let book = json!([row(1, json!({})), row(2, json!({}))]);
    let unclear = [(None, Standing::Unclear), (None, Standing::Unclear)];
    assert_eq!(sent.judge(&book, false, at(12)), unclear);
    sent.found(TAG, "1", at(5));
    let named = |tag: &str| (Some(tag.to_string()), DETAILS);
    let judged = sent.judge(&book, false, at(12));
    assert_eq!(judged, [named(TAG), named(SIBLING)]);

    // Found again as it is, should the owner fail to keep the number; a tag
    // nobody waits for says nothing.
    let sent = one_lost();
    sent.found(SIBLING, "1", at(5));
    sent.found(TAG, "1", at(5));
    let only = json!([row(1, json!({}))]);
    assert_eq!(sent.judge(&only, false, at(6)), [named(TAG)]);
}

/// A book with a tag OpenAlgo sends is from a member that returns them, so
/// a row without the order's own is never taken for it. It may still be the
/// order, with its tag dropped or changed on the way.
#[test]
fn a_member_that_returns_tags_is_asked_for_the_tag_alone() {
    for shown in [SIBLING, "openalgo"] {
        let earlier = json!({"OrderUniqueIdentifier": shown, "OrderQuantity": 1});
        let judged = judged(&one_lost(), &[row(1, earlier), row(2, json!({}))]);
        assert_eq!(judged[1], Standing::Unclear, "{shown}");
    }
    let at_5paisa = |changes: Value| {
        let book = json!([row(1, changes)]);
        one_lost().judge(&book, true, at(2))[0].1
    };
    for unnamed in ["", "openalgo", "454845", "oa0123456789ab"] {
        let shown = json!({"OrderUniqueIdentifier": unnamed});
        assert_eq!(at_5paisa(shown), Standing::Unclear, "{unnamed}");
    }
    for another in [
        json!({"GeneratedBy": "Web"}),
        json!({"OrderStatus": "Rejected"}),
    ] {
        assert_eq!(at_5paisa(another.clone()), Standing::Another, "{another}");
    }
    // Another program's own tag says nothing about ours.
    let other = json!({"OrderUniqueIdentifier": "454845", "OrderQuantity": 1});
    let judged = judged(&one_lost(), &[row(1, other), row(2, json!({}))]);
    assert_eq!(judged[1], DETAILS);
}

#[test]
fn without_tags_the_only_row_it_can_be_is_the_order() {
    assert_eq!(alone(json!({})), DETAILS);
    // Part-filled, also when the rest was cancelled.
    let part = json!({"OrderStatus": "PartiallyFilled", "CumulativeQuantity": 4});
    assert_eq!(alone(part), DETAILS);
    let rest_cancelled = json!({"OrderStatus": "Cancelled", "CumulativeQuantity": 4});
    assert_eq!(alone(rest_cancelled), DETAILS);
    // A MARKET order the member shows as the LIMIT it became.
    assert_eq!(
        alone(json!({"OrderType": "Limit", "OrderPrice": 99.5})),
        DETAILS
    );
}

#[test]
fn an_order_with_other_details_is_never_taken() {
    for other in [
        json!({"ExchangeSegment": "BSECM"}),
        json!({"ExchangeInstrumentID": 2885}),
        json!({"OrderSide": "BUY"}),
        json!({"ProductType": "CNC"}),
        json!({"OrderQuantity": 20}),
        json!({"OrderType": "StopLimit"}),
    ] {
        assert_eq!(alone(other.clone()), Standing::Unclear, "{other}");
    }
    let sent = SentOrders::new(at(-3600));
    let mut limit = payload();
    (limit["orderType"], limit["limitPrice"]) = (json!("LIMIT"), json!(100.5));
    sent.sending(TAG, &limit, at(0));
    let priced = |price: f64| {
        let shown = json!({"OrderType": "Limit", "OrderPrice": price});
        judged(&sent, &[row(1, shown)])[0]
    };
    assert_eq!(priced(100.5), DETAILS);
    assert_eq!(priced(100.0), Standing::Unclear);
}

/// The trader places the same order by hand in the same seconds.
#[test]
fn an_order_placed_by_hand_is_never_taken_and_does_not_hide_the_lost_one() {
    for source in [
        "TWS",
        "Web",
        "MOBILEANDROID",
        "MOBILEIOS",
        "EnterpriseWeb",
        "EnterpriseMobile",
        "EnterpriseTWS",
    ] {
        let by_hand = row(1, json!({"GeneratedBy": source}));
        assert_eq!(
            judged(&one_lost(), std::slice::from_ref(&by_hand)),
            [Standing::Another]
        );
        let both = judged(&one_lost(), &[by_hand, row(2, json!({}))]);
        assert_eq!(both, [Standing::Another, DETAILS], "{source}");
    }
    // A row that does not say, or says something Symphony does not list.
    for source in [json!(""), json!(null), json!("Partner")] {
        let unsaid = row(1, json!({"GeneratedBy": source}));
        assert_eq!(
            judged(&one_lost(), std::slice::from_ref(&unsaid)),
            [Standing::Unclear]
        );
        let both = judged(&one_lost(), &[unsaid, row(2, json!({}))]);
        assert_eq!(both, [Standing::Unclear; 2], "{source}");
    }
}

#[test]
fn two_rows_it_could_be_are_never_guessed_between() {
    let judged = judged(&one_lost(), &[row(1, json!({})), row(2, json!({}))]);
    assert_eq!(judged, [Standing::Unclear; 2]);
}

/// A basket, or a split order's children: the same order several times.
#[test]
fn an_equal_order_of_the_apps_own_is_never_taken() {
    let sent = one_lost();
    sent.sending(SIBLING, &payload(), at(0));
    // Its answer is still on the way: the row could be either.
    let rows = [row(1, json!({}))];
    assert_eq!(judged(&sent, &rows), [Standing::Unclear]);
    let placed = Ok(OrderResponse {
        order_id: "1".into(),
        message: None,
    });
    sent.answered(SIBLING, &placed, at(1));
    assert_eq!(judged(&sent, &rows), [Standing::Another]);
    let both = [row(1, json!({})), row(2, json!({}))];
    assert_eq!(judged(&sent, &both), [Standing::Another, DETAILS]);
}

#[test]
fn an_order_stays_looked_for_until_it_has_a_definite_answer() {
    let rows = [row(1, json!({}))];
    let sent = one_lost();
    sent.answered(TAG, &Err(AppError::uncertain("cut", None)), at(1));
    assert_eq!(judged(&sent, &rows), [DETAILS]);
    sent.answered(TAG, &Err(AppError::Refused("RMS".into())), at(1));
    assert_eq!(judged(&sent, &rows), [Standing::Unclear]);
}

/// An order that ended without a fill would say that the exit failed, and
/// the exit would be sent again while the lost one may be working: a first
/// try the member refused leaves such a row too.
#[test]
fn a_rejected_or_cancelled_row_is_never_taken_by_its_details() {
    for status in ["Rejected", "Cancelled"] {
        let ended = row(1, json!({"OrderStatus": status}));
        assert_eq!(
            judged(&one_lost(), std::slice::from_ref(&ended)),
            [Standing::Another]
        );
        let retried = judged(&one_lost(), &[ended, row(2, json!({}))]);
        assert_eq!(retried, [Standing::Another, DETAILS], "{status}");
    }
}

/// An order of 1.0.14's from this morning that fills now has the same last
/// update as a new one; when it was placed tells them apart.
#[test]
fn an_older_order_that_changes_now_is_never_taken() {
    let old = json!({"OrderGeneratedDateTime": "23-12-2026 09:20:00", "OrderStatus": "Filled",
                     "CumulativeQuantity": 10});
    assert_eq!(alone(old.clone()), Standing::Unclear);
    let both = judged(&one_lost(), &[row(1, old), row(2, json!({}))]);
    assert_eq!(both, [Standing::Unclear, DETAILS]);
    for unread in ["", "10:00:01"] {
        let unread = json!({"OrderGeneratedDateTime": unread});
        assert_eq!(alone(unread.clone()), Standing::Unclear);
        let both = judged(&one_lost(), &[row(1, unread), row(2, json!({}))]);
        assert_eq!(both, [Standing::Unclear; 2], "it could be from any time");
    }
}

/// Orders of an earlier run (1.0.14's before the update, or this version's
/// before a restart) are not known here.
#[test]
fn a_row_from_about_when_the_app_started_is_never_taken() {
    let sent = SentOrders::new(at(-30));
    sent.sending(TAG, &payload(), at(0));
    assert_eq!(judged(&sent, &[row(1, json!({}))]), [Standing::Unclear]);
    let restarted = SentOrders::new(at(-3600));
    assert_eq!(
        judged(&restarted, &[row(1, json!({}))]),
        [Standing::Unclear]
    );
}

/// The order may not be in the book yet, and another program's may be.
#[test]
fn an_order_just_sent_is_not_taken_from_the_first_read() {
    let book = json!([row(
        1,
        json!({"OrderGeneratedDateTime": "23-12-2026 10:00:00"})
    )]);
    let sent = one_lost();
    let soon = at(0) + Duration::milliseconds(900);
    assert_eq!(sent.judge(&book, false, soon), [(None, Standing::Unclear)]);
    assert_eq!(sent.judge(&book, false, at(1))[0].1, DETAILS);
}
