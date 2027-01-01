//! `POST /agent/api/view-data`: a card's read over HTTP, for the signed-in
//! trader's own chat.

use super::*;

const PATH: &str = "/agent/api/view-data";

#[tokio::test]
async fn a_card_reads_only_for_the_signed_in_trader() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let body = json!({"conversation_id": 1, "tool": "funds", "args": {}});
    let (anon, anon_csrf) = h.session(false);
    let asked = with_session(post_json(PATH, body.clone()), &anon, Some(&anon_csrf));
    let (s, _) = h.json(asked).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "anonymous");
    let (s, _) = h
        .json(with_session(post_json(PATH, body.clone()), &cookie, None))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no CSRF token");
    let (s, v) = h
        .json(with_session(post_json(PATH, body), &cookie, Some(&csrf)))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        v,
        json!({"status": "error", "message": "That chat is not here.", "state": "refused"})
    );
}
