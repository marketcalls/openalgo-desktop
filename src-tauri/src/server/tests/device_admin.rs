//! Admin, Device sign-in over the full router (`routes::devices::admin`;
//! web test/test_device_auth_settings.py, the page cases; design 6.8).

use super::*;

const PATH: &str = "/admin/api/device-sign-in";

fn put(body: Value, cookie: &str, csrf: Option<&str>) -> Request<Body> {
    let r = Request::builder()
        .method(Method::PUT)
        .uri(PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    with_session(r, cookie, csrf)
}

/// Web ::test_the_page_reads_it_off_with_the_defaults and
/// ::test_the_page_needs_a_signed_in_session.
#[tokio::test]
async fn the_page_reads_it_off_with_the_defaults() {
    let h = H::new();
    h.setup();
    let (anon, _) = h.session(false);
    let (s, _) = h.json(with_session(get(PATH), &anon, None)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (cookie, _) = h.session(true);
    let (s, headers, body) = h.send(with_session(get(PATH), &cookie, None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v,
        json!({
            "status": "success",
            "settings": {"enabled": false, "write_enabled": true},
            "defaults": {"enabled": false, "write_enabled": true},
            "state": {"ready": false, "reason": "turned_off", "pepper_ok": true,
                      "preparation_failed": false, "active_devices": 0,
                      "docker_gateway_untrusted": null, "docker_trusted": ""},
            "updated_at": null,
            "updated_by": null,
        })
    );
}

/// Web ::test_the_page_turns_it_on_without_a_restart and
/// ::test_a_save_needs_the_csrf_token.
#[tokio::test]
async fn the_page_turns_it_on_without_a_restart() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let (s, _) = h.json(put(json!({"enabled": true}), &cookie, None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a save needs the CSRF token");
    assert!(!crate::device_auth::settings::current(h.ctx()).enabled);
    let (s, v) = h
        .json(put(json!({"enabled": true}), &cookie, Some(&csrf)))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["changed"], json!(["enabled"]));
    assert_eq!(v["state"]["ready"], true);
    assert_eq!(v["updated_by"], USER);
    assert!(v["updated_at"].as_str().unwrap().ends_with('Z'));
    let (_, v) = h
        .json(put(json!({"enabled": true}), &cookie, Some(&csrf)))
        .await;
    assert_eq!(v["changed"], json!([]));
}

/// Web ::test_a_value_that_cannot_be_stored_is_answered_with_its_field and
/// test_device_auth_settings.py::test_a_body_that_is_not_an_object_is_refused.
#[tokio::test]
async fn a_value_that_cannot_be_stored_is_answered_with_its_field() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let cases = [
        (
            json!({"trusted_proxies": "10.0.0.1"}),
            json!({"status": "error", "field": "trusted_proxies",
                   "message": "'trusted_proxies' is not a device sign-in setting."}),
        ),
        (
            json!({"enabled": "yes"}),
            json!({"status": "error", "field": "enabled",
                   "message": "Device sign-in must be true or false."}),
        ),
        (
            json!(["enabled"]),
            json!({"status": "error", "field": null,
                   "message": "The settings must be sent as a JSON object."}),
        ),
    ];
    for (body, answer) in cases {
        let (s, v) = h.json(put(body.clone(), &cookie, Some(&csrf))).await;
        assert_eq!((s, v), (StatusCode::BAD_REQUEST, answer), "{}", body);
    }
}
