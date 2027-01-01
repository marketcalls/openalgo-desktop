//! What a card asks over HTTP, for the signed-in trader's own chat: its
//! reads (`POST /agent/api/view-data`) and keeping what was picked in it
//! (`PUT /agent/api/views/{id}/{view}/state`).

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

#[tokio::test]
async fn picked_values_are_kept_only_for_the_signed_in_trader() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let (anon, anon_csrf) = h.session(false);
    let put = |path: &str, body: &Value| {
        let mut asked = post_json(path, body.clone());
        *asked.method_mut() = Method::PUT;
        asked
    };
    let path = "/agent/api/views/1/0123456789ab/state";
    let body = json!({"state": {"$symbol": "INFY"}});
    let asked = with_session(put(path, &body), &anon, Some(&anon_csrf));
    assert_eq!(h.json(asked).await.0, StatusCode::UNAUTHORIZED);
    let asked = with_session(put(path, &body), &cookie, None);
    assert_eq!(h.json(asked).await.0, StatusCode::BAD_REQUEST);
    for (path, status, said) in [
        (path, StatusCode::NOT_FOUND, "That chat is not here."),
        (
            "/agent/api/views/1/not-a-view/state",
            StatusCode::BAD_REQUEST,
            "These values are not ones a view keeps.",
        ),
    ] {
        let asked = with_session(put(path, &body), &cookie, Some(&csrf));
        let (answered, v) = h.json(asked).await;
        assert_eq!(answered, status);
        assert_eq!(v, json!({"status": "error", "message": said}));
    }
}
