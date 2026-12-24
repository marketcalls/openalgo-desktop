//! Tests for [`super`]: which of the brokers' documented answers end a
//! session, and that nothing else does.

use super::*;
use crate::brokers::common::outcome::note_server_error;
use crate::brokers::{angel, dhan, families, fyers, motilal, sahi, upstox, zerodha};
use reqwest::StatusCode;
use serde_json::{json, Value};

fn recorded(text: &str, case: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap()[case].clone()
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap()
}

async fn ends(answer: impl FnOnce() -> AppError) -> bool {
    let (e, refused) = watching(async { answer() }).await;
    if refused {
        assert!(matches!(e, AppError::Auth(_)), "{:?}", e);
    }
    refused
}

/// The answers recorded or documented for a session that has ended.
#[tokio::test]
async fn a_documented_refusal_ends_the_session() {
    let kite = recorded(
        include_str!("../../../../tests/fixtures/brokers/zerodha/errors.json"),
        "token_expired",
    );
    assert!(ends(|| zerodha::kite_error(word(&kite, "error_type"), word(&kite, "message"))).await);
    let smart = recorded(
        include_str!("../../../../tests/fixtures/brokers/angel/errors.json"),
        "token_expired",
    );
    assert!(ends(|| angel::angel_error(word(&smart, "errorcode"), word(&smart, "message"))).await);
    let up = recorded(
        include_str!("../../../../tests/fixtures/brokers/upstox/books.json"),
        "token_expired",
    );
    assert!(ends(|| upstox::upstox_error(StatusCode::UNAUTHORIZED, &up)).await);
    let dh = recorded(
        include_str!("../../../../tests/fixtures/brokers/dhan/errors.json"),
        "invalid_token",
    );
    assert!(ends(|| dhan::dhan_error(&dh).unwrap()).await);
    assert!(ends(|| fyers::fyers_error(200, -16, "Could not authenticate the user")).await);
    let mo = json!({"status": "FAILURE", "message": "Invalid Token", "errorcode": "MO8001"});
    assert!(ends(|| motilal::motilal_error(StatusCode::OK, &mo, "x")).await);
    let sa = json!({"code": "UNAUTHORIZED", "message": "x"});
    assert!(ends(|| sahi::error_for(StatusCode::UNAUTHORIZED, &sa, "/funds")).await);
    assert!(
        ends(|| families::noren::transport::noren_error(
            "Shoonya",
            "Session Expired :  Invalid Session Key"
        ))
        .await
    );
}

/// A refused order, a rate limit, a missing permission, an address the
/// broker does not know, or a bare status end nothing.
#[tokio::test]
async fn no_other_answer_ends_the_session() {
    for (kind, message) in [
        (
            "PermissionException",
            "Insufficient permission for that call.",
        ),
        ("NetworkException", "Gateway timed out"),
        ("MarginException", "Insufficient funds."),
        ("", ""),
    ] {
        assert!(
            !ends(|| zerodha::kite_error(kind, message)).await,
            "{}",
            kind
        );
    }
    assert!(!ends(|| angel::angel_error("AB4008", "Insufficient funds")).await);
    assert!(!ends(|| angel::angel_error("AB9003", "Invalid client id")).await);
    assert!(!ends(|| upstox::upstox_error(StatusCode::UNAUTHORIZED, &Value::Null)).await);
    assert!(!ends(|| dhan::error_for("", "805", "Too many requests")).await);
    assert!(!ends(|| dhan::error_for("", "810", "Client ID is invalid")).await);
    assert!(!ends(|| fyers::fyers_error(429, -429, "")).await);
    let ip = json!({"status": "FAILURE", "message": "x", "errorcode": "MO2035"});
    assert!(!ends(|| motilal::motilal_error(StatusCode::OK, &ip, "x")).await);
    let ip = json!({"code": "IP_NOT_ALLOWED", "message": "x"});
    assert!(!ends(|| sahi::error_for(StatusCode::FORBIDDEN, &ip, "/funds")).await);
    let noren = families::noren::transport::noren_error;
    assert!(!ends(|| noren("Shoonya", "Invalid Input : uid or token is missing")).await);
    assert!(!ends(|| noren("Shoonya", "Server Timeout :  ")).await);
}

/// A server error's body, or a throttled answer, is no answer about the
/// session, whatever it says and whichever came first.
#[tokio::test]
async fn an_outage_never_ends_the_session() {
    let refused = || zerodha::kite_error("TokenException", "x");
    let (_, ended) = watching(async {
        note_server_error();
        refused()
    })
    .await;
    assert!(!ended);
    let (_, ended) = watching(async {
        let e = refused();
        note_undecided();
        e
    })
    .await;
    assert!(!ended);
    // Outside a watch the mark is nothing.
    assert!(matches!(
        by_broker(AppError::Auth("x".into())),
        AppError::Auth(_)
    ));
}
