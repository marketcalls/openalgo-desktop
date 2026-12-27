//! What the page has to say itself. In Analyzer mode it leaves the message of
//! an order to the event of that order (`analyzer_update`).

use super::closes::Page;
use super::old_stops::{why, ORDER};
use super::*;

/// In Analyzer mode the page leaves the message of an order to the event of
/// that order. An answer made before there was one says so (`unannounced`),
/// or the trader sees no order and no reason; one an order has announced does
/// not, or they read it twice.
#[tokio::test]
async fn an_answer_no_order_announced_says_so() {
    let p = Page::open().await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!((s, &b["unannounced"]), (StatusCode::CONFLICT, &json!(true)));
    let order = json!({"symbol": OPT, "exchange": "NFO", "action": "BUY", "quantity": 100});
    let (s, b) = p.post(ORDER, order).await;
    assert_eq!(
        (s, &b["unannounced"]),
        (StatusCode::BAD_REQUEST, &json!(true)),
        "{b}"
    );

    // The stop's exit is out, so F6 sends nothing for its position.
    p.holds(&[(OPT, 65)]);
    p.lists(&[OPT], "live");
    p.save_stop("live").await;
    p.price(94.0).await;
    let (s, b) = p.close_all().await;
    assert_eq!((s, &b["status"]), (StatusCode::OK, &json!("error")), "{b}");
    assert_eq!(b["unannounced"], json!(true), "{b}");
}

/// The broker refused the order itself: its event has told the trader.
#[tokio::test]
async fn an_order_the_broker_refused_was_announced() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.lists(&[OPT], "live");
    p.answers(&[Err("No margin"), Err("No margin"), Err("No margin")]);
    for (_, b) in [p.buy().await, p.close(OPT, 65).await, p.close_all().await] {
        assert_eq!(b["status"], "error", "{b}");
        assert!(why(&b).contains("No margin"), "{b}");
        assert_eq!(b.get("unannounced"), None, "{b}");
    }
}
