//! The web's own answers (`test/test_order_outcome.py`, openalgo#2909),
//! both ways: refusals as brokers send them, and errors that brokers have
//! sent for orders that were, or may have been, placed.

use super::super::{classify, note_answer, placing, refusal, PlaceOutcome};
use super::*;
use crate::brokers::types::OrderResponse;
use crate::error::{AppError, Result};
use crate::services::order_service::broker_error_reply;
use serde_json::json;

fn open(status: u16, body: &Value) -> bool {
    leaves_open(status, body.to_string().as_bytes())
}

fn said(message: &str) -> Value {
    json!({"status": "error", "message": message})
}

#[test]
fn every_pattern_compiles() {
    for p in [&MAY_EXIST, &SUCCESSFUL, &BROKE, &RATE_LIMITED] {
        assert!(p.is_some());
    }
}

#[test]
fn a_brokers_stated_reason_is_a_refusal() {
    let refusals = [
        // Zerodha
        (
            400,
            json!({"status": "error", "error_type": "MarginException", "message": "Insufficient funds. Required margin is 228365.92 but available margin is 228358.50."}),
        ),
        // Angel One
        (
            200,
            json!({"message": "Invalid Product Type", "errorcode": "AB1012", "status": false}),
        ),
        (
            200,
            json!({"message": "The order cannot be processed as the token is categorized under cautionary listings by the exchange.", "errorcode": "AB4036", "status": false, "data": null}),
        ),
        // Upstox
        (
            400,
            json!({"status": "error", "errors": [{"errorCode": "UDAPI100500", "message": "Market orders are not allowed on stock options. Place a limit order instead.", "propertyPath": null, "invalidValue": null}]}),
        ),
        (
            400,
            json!({"status": "error", "errors": [{"errorCode": "UDAPI100074", "message": "The Place order API is accessible from 5:30 AM to 12:00 AM IST daily"}]}),
        ),
        // Fyers
        (
            200,
            json!({"s": "error", "code": -99, "message": "RED:Margin Shortfall:INR 19867.68 Available:INR 109596.67", "id": "25012000002697"}),
        ),
        // Dhan
        (
            400,
            json!({"errorType": "Order_Error", "errorCode": "DH-906", "errorMessage": "Basic Order Validation has Failed"}),
        ),
        // Kotak
        (
            400,
            json!({"stat": "Not_Ok", "emsg": "RMS:Margin Exceeds, Insufficient Funds", "stCode": 1005}),
        ),
        // Groww
        (
            400,
            json!({"status": "FAILURE", "error": {"code": "GA001", "message": "Invalid trading symbol.", "metadata": null}}),
        ),
        (
            200,
            json!({"status": "SUCCESS", "payload": {"groww_order_id": "GMK1", "order_status": "REJECTED", "remark": "Insufficient margin"}}),
        ),
        // Flattrade, Shoonya
        (
            200,
            json!({"stat": "Not_Ok", "emsg": "Invalid Input : Order Recieved 11 in a current second exceeds Limit 10 for user"}),
        ),
        (
            200,
            json!({"stat": "Not_Ok", "emsg": "Error Occurred : 2 \"invalid input\""}),
        ),
        // IIFL Capital, an XTS broker, Alice Blue, 5paisa
        (
            200,
            json!({"status": "EC954", "message": "Invalid quantity for the lot size"}),
        ),
        (
            400,
            json!({"type": "error", "code": "e-orders-0005", "description": "Invalid quantity"}),
        ),
        (200, json!({"status": "Not_Ok", "message": "EC912"})),
        (
            200,
            json!({"head": {"status": "0", "statusDescription": "Success"}, "body": {"BrokerOrderID": 0, "Status": 1, "Message": "Insufficient margin"}}),
        ),
        // A crypto venue's bare code
        (
            400,
            json!({"success": false, "error": {"code": "insufficient_margin"}}),
        ),
        (400, said("Invalid order type. Please try again.")),
        (400, said("Check the order quantity")),
        (400, said("Order price is outside the daily price band")),
        (400, said("The modification was unsuccessful")),
        // A validation error on a single text, or on a list of them
        (400, json!({"error": "invalid credentials"})),
        (
            422,
            json!([{"errors": ["price must be a multiple of 0.05"]}]),
        ),
    ];
    for (status, body) in refusals {
        assert!(!open(status, &body), "{status} {body}");
    }
}

#[test]
fn an_error_that_may_belong_to_a_placed_order_leaves_it_open() {
    let unclear = [
        (
            400,
            json!({"status": "error", "errors": [{"errorCode": "UDAPI100500", "message": "Something went wrong... please contact us"}]}),
        ),
        (
            200,
            json!({"s": "error", "code": -99, "message": " ", "id": "25012000002697"}),
        ),
        (
            200,
            json!({"status": false, "message": "Something Went Wrong, Please Try After Sometime", "errorcode": "AB1004"}),
        ),
        (
            200,
            json!({"status": "EC003", "message": "Something went wrong, please try after some time"}),
        ),
        (200, json!({"status": "Not_Ok", "message": "EC003"})),
        (
            400,
            json!({"stCode": 32, "errMsg": "error from core", "stat": "Put Order Response : PlaceOrderResponse Failed :Client Order Id Error Client OrderID already exists Data: 0"}),
        ),
        (
            400,
            json!({"status": "FAILURE", "error": {"code": "GA007", "message": "Duplicate order reference id"}}),
        ),
        (
            400,
            json!({"status": "FAILURE", "error": {"code": "GA003", "message": "Unable to serve request currently"}}),
        ),
        (
            200,
            json!({"status": "failure", "error": {"msg": "no order number in RS response"}}),
        ),
        (
            400,
            json!({"status": "error", "error_type": "NetworkException", "message": "Gateway timed out"}),
        ),
        (
            200,
            json!({"status": false, "message": "Error not specified", "errorcode": "AB2000", "data": null}),
        ),
        (
            400,
            json!({"errorType": "Others", "errorCode": "DH-910", "errorMessage": "Unknown error"}),
        ),
        // The code alone tells, whatever is written beside it.
        (
            400,
            json!({"errorCode": "DH-908", "errorMessage": "Order could not be taken"}),
        ),
        (
            400,
            json!({"errorCode": "DH-909", "errorMessage": "Order could not be taken"}),
        ),
        // A failure that gives no reason.
        (400, json!({"status": "error"})),
        (400, json!({})),
        (400, json!({"status": "error", "message": "", "data": {}})),
        (
            200,
            json!({"status": false, "message": null, "errorcode": ""}),
        ),
    ];
    for (status, body) in unclear {
        assert!(open(status, &body), "{status} {body}");
    }
    for message in [
        "Unable to process your request. Please try again.",
        "Order status not known, please check the order book",
        "Please verify your orderbook before placing it again",
        "Check order status",
        "See the trade book",
        "Your order is being processed",
        "Connection reset by OMS",
        "OMS is not reachable",
        "Server error",
        "Rate limit reached, check the order book",
        "Order placed successfully but not confirmed",
    ] {
        assert!(open(400, &said(message)), "{message}");
        assert!(open(200, &said(message)), "{message}");
    }
}

/// Too many requests is a refusal in whatever form it comes, unless it says
/// that the order may exist.
#[test]
fn a_rate_limit_is_a_refusal_whatever_its_form() {
    for (status, body) in [
        (429, "<html><h1>429 Too Many Requests</h1></html>"),
        (429, "Please try again after some time"),
        (429, ""),
        (429, r#"{"status":"error","message":"Try again later"}"#),
        (403, "Access denied because of exceeding access rate"),
        (
            400,
            r#"{"status":"error","message":"Too many requests, try again later"}"#,
        ),
    ] {
        assert!(!leaves_open(status, body.as_bytes()), "{status} {body}");
    }
    let may_exist =
        json!({"status": "EC003", "message": "Something went wrong, please try after some time"});
    assert!(open(429, &may_exist));
    assert!(!is_rate_limit(400, b"Too many requests"));
    assert!(!is_rate_limit(403, b"Forbidden"));
}

/// No answer about the order, whatever comes with it, and a body nobody can
/// read.
#[test]
fn a_timeout_a_redirect_and_a_page_say_nothing() {
    let refusal = said("Insufficient funds").to_string();
    for status in [302, 408, 499, 500, 502, 503, 504] {
        assert!(leaves_open(status, refusal.as_bytes()), "{status}");
    }
    for body in [
        "",
        "<html>Forbidden</html>",
        "null",
        "[]",
        "42",
        r#""ok""#,
        r#"{"status":"err"#,
    ] {
        for status in [200, 400, 403, 404] {
            assert!(leaves_open(status, body.as_bytes()), "{status} {body}");
        }
    }
}

/// An order placed by an adapter that marks every error it reads as a
/// refusal, after `answers`.
async fn placed(answers: &[(u16, &str)]) -> PlaceOutcome {
    let r: Result<OrderResponse> = placing(async {
        for (status, body) in answers {
            note_answer(*status, body.as_bytes());
        }
        Err(refusal("The broker's words"))
    })
    .await;
    classify(&r)
}

/// The judgement is on the answer the refusal was read from: the last one.
/// What came before it counts only when it was no answer at all.
#[tokio::test]
async fn a_refusal_is_judged_by_the_answer_it_came_from() {
    let margin = r#"{"status":"error","message":"Insufficient funds"}"#;
    let broke = r#"{"status":"error","message":"Something went wrong"}"#;
    // The adapter's own refusal, with nothing sent.
    assert!(!placed(&[]).await.is_uncertain());
    assert!(!placed(&[(400, margin)]).await.is_uncertain());
    assert!(placed(&[(400, broke)]).await.is_uncertain());
    // A sign-in before the order says "successful" too.
    let signed_in = r#"{"status":"success","message":"Login successful"}"#;
    assert!(!placed(&[(200, signed_in), (400, margin)])
        .await
        .is_uncertain());
    for lost in [408, 499, 503] {
        assert!(placed(&[(lost, margin), (400, margin)])
            .await
            .is_uncertain());
    }
    // The broker's words stay what the API answers, as on the web.
    let r: AppError = placing(async {
        note_answer(400, broke.as_bytes());
        refusal("Something went wrong")
    })
    .await;
    let reply = broker_error_reply(&r, "internal");
    assert_eq!(
        (reply.status, reply.message().as_str()),
        (400, "Something went wrong")
    );
}

/// A split through the API goes on after an error the broker stated, however
/// unclear, and not after an answer that was lost: a server error, whatever
/// came with it or after it.
#[tokio::test]
async fn an_unclear_error_the_broker_stated_is_told_from_a_lost_answer() {
    let broke = r#"{"status":"error","message":"Something went wrong"}"#;
    for (answers, stated) in [
        (&[(400, broke)][..], true),
        (&[(408, broke)], true),
        (&[(408, "")], true),
        (&[(503, broke)], false),
        (&[(503, broke), (400, broke)], false),
    ] {
        let PlaceOutcome::Uncertain { stated_error, .. } = placed(answers).await else {
            panic!("{answers:?} leaves the order open");
        };
        assert_eq!(stated_error, stated, "{answers:?}");
    }
}

/// Outside a placement nothing is judged: a refused cancel or read is the
/// broker's error it was.
#[test]
fn nothing_is_judged_outside_a_placement() {
    note_answer(400, br#"{"message":"Something went wrong"}"#);
    assert!(matches!(refusal("x"), AppError::Broker(_)));
}
