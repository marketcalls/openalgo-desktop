//! The sign-in flow end to end at service level: the trader's side
//! (`approvals`), the device's side (`grants`: poll, refresh, the devices),
//! sign-outs and account events (`signout`), and races (`races`); plus the
//! token endpoint's dispatch and the "a failed check is never a sign-out"
//! rule (design revision M3), here.

mod approvals;
mod grants;
mod races;
mod signout;

use super::*;
use crate::device_auth::tests::{local, tunnel, Fx, MOBILE};

fn token_request<'a>(grant: &'a str, client: &'a str) -> TokenRequest<'a> {
    TokenRequest {
        grant_type: Some(grant),
        client_id: Some(client),
        device_code: Some("x"),
        refresh_token: Some("oadr_x"),
        scope: None,
    }
}

fn refuse_all(_: CredentialWindow<'_>) -> bool {
    false
}

fn admit_all(_: CredentialWindow<'_>) -> bool {
    true
}

/// Web test/test_device_oauth_endpoints.py (the service half of the token
/// endpoint's order): the plain-HTTP rule, then the grant type, then the
/// client.
#[tokio::test]
async fn the_token_endpoint_checks_in_the_designs_order() {
    let fx = Fx::new();
    let foreign = Peer::new(crate::server::source::Source::Tunnel, false);
    let e = token(
        fx.ctx(),
        &token_request("bogus", "nobody"),
        &foreign,
        &mut admit_all,
    )
    .unwrap_err();
    assert_eq!(e.error, "invalid_request", "the plain-HTTP rule first");
    let missing = TokenRequest::default();
    let e = token(fx.ctx(), &missing, &local(), &mut admit_all).unwrap_err();
    assert_eq!((e.error, e.description), ("invalid_request", INCOMPLETE));
    let e = token(
        fx.ctx(),
        &token_request("password", "nobody"),
        &local(),
        &mut admit_all,
    )
    .unwrap_err();
    assert_eq!(e.error, "unsupported_grant_type");
    let e = token(
        fx.ctx(),
        &token_request(REFRESH_GRANT, "openalgo-desktop"),
        &local(),
        &mut admit_all,
    )
    .unwrap_err();
    assert_eq!(e.error, "invalid_client");
    let e = token(
        fx.ctx(),
        &token_request(DEVICE_CODE_GRANT, MOBILE),
        &tunnel(),
        &mut admit_all,
    )
    .unwrap_err();
    assert_eq!(e.error, "invalid_grant", "the built-in tunnel is TLS");
}

/// Design 6.3 and revision M3: an unknown credential is `invalid_grant`
/// marked for the handler to count; a known one is charged to its own
/// window, and over it is a 429, never `invalid_grant`.
#[tokio::test]
async fn unknown_credentials_are_marked_and_known_ones_charge_their_window() {
    let fx = Fx::new();
    let e = fx.poll("not-a-code").unwrap_err();
    assert!(e.unknown_credential && e.error == "invalid_grant");
    let e = fx.refresh("oadr_not-a-token", None).unwrap_err();
    assert!(e.unknown_credential && e.error == "invalid_grant");
    let s = fx.start(&local(), None);
    let e = poll::poll(fx.ctx(), &s.device_code, MOBILE, &local(), &mut refuse_all).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.retry_after),
        ("temporarily_unavailable", 429, Some(60))
    );
    assert!(!e.unknown_credential);
    let d = fx.device(&["read:market"]);
    let r = refresh::Refresh {
        refresh_token: &d.refresh_token,
        client_id: MOBILE,
        scope: None,
    };
    let e = refresh::refresh(fx.ctx(), &r, &local(), &mut refuse_all).unwrap_err();
    assert_eq!(e.status, 429);
    assert!(
        fx.refresh(&d.refresh_token, None).is_ok(),
        "refused before any change"
    );
}

/// Design revision M3 (a), (b): a lookup that fails is a server error, or
/// 404 `server_not_ready` when OpenAlgo locked meanwhile; never
/// `invalid_grant`, which signs a phone out, and never counted.
#[tokio::test]
async fn a_failed_lookup_is_never_invalid_grant() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    fx.conn()
        .execute_batch("ALTER TABLE device_refresh_tokens RENAME TO gone")
        .unwrap();
    let e = fx.refresh(&d.refresh_token, None).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.unknown_credential),
        ("server_error", 500, false)
    );
    fx.conn()
        .execute_batch("ALTER TABLE gone RENAME TO device_refresh_tokens")
        .unwrap();
    fx.ctx().security.lock();
    let e = fx.refresh(&d.refresh_token, None).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.unknown_credential),
        ("server_not_ready", 404, false)
    );
    let e = fx.poll("any-code").unwrap_err();
    assert_eq!(e.error, "server_not_ready");
    assert!(
        fx.grant(&d.device_id).revoked_at.is_none(),
        "nobody was signed out"
    );
}

/// Design 6.1 and 6.2: the gate of the machine endpoints, and its 404s.
#[tokio::test]
async fn the_machine_gate_answers_turned_off_and_not_ready() {
    let fx = Fx::off();
    let e = machine_gate(fx.ctx()).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.description),
        ("turned_off", 404, TURNED_OFF)
    );
    crate::device_auth::settings::change(fx.ctx(), &serde_json::json!({"enabled": true}), "t")
        .unwrap();
    assert!(machine_gate(fx.ctx()).is_ok());
    fx.ctx().security.lock();
    let e = machine_gate(fx.ctx()).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.description),
        ("server_not_ready", 404, NOT_READY_LOCKED)
    );
}

/// The answers the handlers send serialize with sorted keys, nested ones
/// included, as the web's `jsonify` sends them (Flask's `sort_keys`):
/// written straight from the struct, they match the same value written
/// through `serde_json::Value`, whose maps are sorted.
#[tokio::test]
async fn every_answer_serializes_with_sorted_keys() {
    fn sorted<T: serde::Serialize>(what: &str, v: &T) {
        let direct = serde_json::to_string(v).unwrap();
        let through_value = serde_json::to_value(v).unwrap().to_string();
        assert_eq!(direct, through_value, "{} keys are not in name order", what);
    }
    let fx = Fx::new();
    let d = fx.device(&["read:market", "write:orders"]);
    sorted("the token response", &d);
    let s = fx.start(&local(), None);
    let page = approval::lookup_request(fx.ctx(), &s.user_code, "trader", &local())
        .unwrap()
        .unwrap();
    sorted("the approval page", &page);
    sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap();
    let _ = fx.device(&["read:market"]);
    let list = devices::list_devices(fx.ctx(), "trader").unwrap();
    assert!(!list.active.is_empty() && !list.recent.is_empty());
    sorted("Connected devices", &list);
    let catalogue = pages::catalogue_page(
        fx.ctx(),
        "trader",
        false,
        crate::server::source::Source::Local,
    )
    .unwrap();
    sorted("the catalogue", &catalogue);
    sorted("a catalogue scope", &catalogue.scopes[0]);
}
