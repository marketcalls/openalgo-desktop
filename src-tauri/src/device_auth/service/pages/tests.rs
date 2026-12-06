use super::*;
use crate::device_auth::tests::{local, Fx};

/// Web test/test_devices_api.py::test_approve_refusals_each_have_their_sentence:
/// every reason the page branches on has the web's status and its own
/// sentence; an unknown reason is answered as a failure.
#[test]
fn every_refusal_has_the_webs_status_and_sentence() {
    let statuses = [
        ("gone", 404),
        ("not_fresh", 403),
        ("locked", 403),
        ("no_api_key", 409),
        ("invalid_scope", 400),
        ("code_required", 400),
        ("code_mismatch", 400),
        ("denied", 410),
        ("wrong", 400),
        ("totp_required", 400),
        ("unknown_device", 404),
        ("busy", 429),
        ("failed", 500),
        ("turned_off", 403),
        ("server_not_ready", 503),
    ];
    assert_eq!(statuses.len(), SENTENCES.len());
    for (reason, status) in statuses {
        let r = refuse(reason);
        assert_eq!(r.status, status, "{}", reason);
        assert_eq!(r.body["status"], "error");
        assert_eq!(r.body["reason"], reason);
        assert!(!r.body["message"].as_str().unwrap().is_empty());
    }
    let r = refuse("no_such_reason");
    assert_eq!((r.status, r.body["reason"].as_str()), (500, Some("failed")));
}

/// Web test/test_devices_api.py::test_signing_out_another_users_device_is_404:
/// a device that is not this user's is `unknown_device` and stays signed in.
#[tokio::test]
async fn signing_out_another_users_device_is_unknown() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let r = sign_out(fx.ctx(), "someone-else", &d.device_id);
    assert_eq!(
        (r.status, r.body["reason"].as_str()),
        (404, Some("unknown_device"))
    );
    assert!(super::super::devices::live_grant(fx.ctx(), &d.device_id)
        .unwrap()
        .is_some());
    let r = sign_out(fx.ctx(), "trader", &d.device_id);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["message"], SIGNED_OUT);
}

/// Web test/test_devices_api.py::test_approve_with_a_malformed_body_changes_nothing:
/// scopes that are not a list of requested names are `invalid_scope`.
#[tokio::test]
async fn an_approval_with_malformed_scopes_changes_nothing() {
    let fx = Fx::new();
    let s = fx.start(&local(), None);
    let peer = local();
    let who = Approving {
        username: "trader",
        peer: &peer,
        password_fresh: true,
    };
    for scopes in [
        json!("read:market"),
        json!([]),
        json!([1]),
        json!(["write:charts"]),
    ] {
        let body = json!({"user_code": s.user_code, "scopes": scopes});
        let r = approve(fx.ctx(), body.as_object().unwrap(), &who);
        assert_eq!(r.body["reason"], "invalid_scope", "{}", body);
    }
    let body = json!({"user_code": s.user_code, "scopes": ["read:market"]});
    let r = approve(fx.ctx(), body.as_object().unwrap(), &who);
    assert_eq!(r.status, 200, "{}", r.body);
}
