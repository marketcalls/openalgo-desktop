use super::*;
use crate::device_auth::network::HTTPS_REQUIRED;
use crate::device_auth::tests::{lan, local, tunnel, Fx, MOBILE};

fn row_of(fx: &Fx, s: &AuthorizationStart) -> store::requests::RequestRow {
    let digest = codes::digest(fx.ctx(), &s.device_code).unwrap();
    store::requests::by_device_code(&fx.conn(), &digest)
        .unwrap()
        .unwrap()
}

fn start_with(
    fx: &Fx,
    client_id: &str,
    scope: Option<&str>,
    name: Option<&str>,
    peer: &Peer,
) -> Result<AuthorizationStart, DeviceFlowError> {
    start_authorization(
        fx.ctx(),
        &StartRequest {
            client_id: Some(client_id),
            scope,
            device_name: name,
            peer,
            host: "192.168.1.20:5000",
            user_agent: Some("OpenAlgoMobile/0.3.0"),
        },
    )
}

/// Web test/test_device_auth_requests.py::test_a_new_request_is_pending_and_stores_digests_only
#[tokio::test]
async fn a_new_request_is_pending_and_stores_digests_only() {
    let fx = Fx::new();
    let s = start_with(&fx, MOBILE, None, Some("Pixel 8"), &lan("192.168.1.23")).unwrap();
    assert_eq!((s.expires_in, s.interval), (600, 5));
    let normalized = codes::normalize_user_code(&s.user_code).unwrap();
    let row = row_of(&fx, &s);
    assert_eq!(row.status, "pending");
    // Charts is in the client's defaults but not grantable until chart
    // sync serves devices (design revision R2.2).
    let expected = if crate::device_auth::charts::offered() {
        "read:market read:account write:orders read:charts"
    } else {
        "read:market read:account write:orders"
    };
    assert_eq!(row.requested_scopes, expected);
    assert_eq!(row.request_ip.as_deref(), Some("192.168.1.23"));
    assert_eq!(row.request_network.as_deref(), Some("local network"));
    assert_eq!(row.request_host.as_deref(), Some("192.168.1.20:5000"));
    assert_eq!(row.device_name, "Pixel 8");
    let c = fx.conn();
    let user_digest: String = c
        .query_row(
            "SELECT user_code_digest FROM device_authorizations WHERE id = ?1",
            [row.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(user_digest, codes::digest(fx.ctx(), &normalized).unwrap());
    let dump: String = c
        .query_row(
            "SELECT group_concat(device_code_digest || user_code_digest || client_id ||
                 device_name || requested_scopes || request_host || user_agent)
               FROM device_authorizations",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for plain in [&s.device_code, &s.user_code, &normalized] {
        assert!(!dump.contains(plain.as_str()), "{}", plain);
    }
    let logs = fx.ctx().logs.conn().unwrap();
    let (fields, all): (String, String) = logs
        .query_row(
            "SELECT (SELECT fields FROM device_auth_audit WHERE event = 'request.created'),
                    group_concat(fields) FROM device_auth_audit",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let entry: serde_json::Value = serde_json::from_str(&fields).unwrap();
    assert_eq!(entry["client_id"], "openalgo-mobile");
    assert_eq!(entry["network"], "local network");
    for plain in [&s.device_code, &s.user_code, &normalized] {
        assert!(!all.contains(plain.as_str()));
    }
}

/// Web test/test_device_auth_requests.py::test_unknown_client_and_bad_scope_are_refused
#[tokio::test]
async fn unknown_client_and_bad_scope_are_refused() {
    let fx = Fx::new();
    let peer = local();
    let e = start_with(&fx, "openalgo-desktop", None, None, &peer).unwrap_err();
    assert_eq!(e.error, "invalid_client");
    let e = start_with(&fx, "", None, None, &peer).unwrap_err();
    assert_eq!((e.error, e.description), ("invalid_request", INCOMPLETE));
    for scope in ["write:charts", "admin", "read:market write:charts"] {
        let e = start_with(&fx, MOBILE, Some(scope), None, &peer).unwrap_err();
        assert_eq!(e.error, "invalid_scope", "{}", scope);
    }
}

/// Web test/test_device_auth_requests.py::test_device_name_is_cleaned
#[tokio::test]
async fn device_name_is_cleaned() {
    let fx = Fx::new();
    let s = start_with(&fx, MOBILE, None, Some("P\u{0456}xel"), &local()).unwrap();
    assert_eq!(row_of(&fx, &s).device_name, "OpenAlgo Mobile");
}

/// Web test/test_device_auth_requests.py::test_the_21st_pending_request_is_refused
#[tokio::test]
async fn the_21st_pending_request_is_refused() {
    let fx = Fx::new();
    for i in 0..20 {
        start_with(&fx, MOBILE, None, None, &lan(&format!("10.0.{}.1", i))).unwrap();
    }
    let e = start_with(&fx, MOBILE, None, None, &lan("10.0.99.1")).unwrap_err();
    assert_eq!(
        (e.error, e.status, e.retry_after),
        ("temporarily_unavailable", 429, Some(60))
    );
}

/// Web test/test_device_auth_requests.py::test_the_fourth_pending_request_from_one_address_is_refused
#[tokio::test]
async fn the_fourth_pending_request_from_one_address_is_refused() {
    let fx = Fx::new();
    for _ in 0..3 {
        start_with(&fx, MOBILE, None, None, &lan("10.0.0.7")).unwrap();
    }
    let e = start_with(&fx, MOBILE, None, None, &lan("10.0.0.7")).unwrap_err();
    assert_eq!(e.status, 429);
    assert!(e.description.contains("Too many sign-in requests"));
    start_with(&fx, MOBILE, None, None, &lan("10.0.0.8")).unwrap();
}

/// Design revision M8: every caller through the tunnel is one address, so
/// they share the per-address cap (a residual recorded in
/// `known-residuals.md`).
#[tokio::test]
async fn tunnel_callers_share_one_per_address_cap() {
    let fx = Fx::new();
    for _ in 0..3 {
        start_with(&fx, MOBILE, None, None, &tunnel()).unwrap();
    }
    assert_eq!(
        start_with(&fx, MOBILE, None, None, &tunnel())
            .unwrap_err()
            .status,
        429
    );
}

/// Web test/test_device_auth_requests.py::test_expired_requests_do_not_count_toward_the_caps
#[tokio::test]
async fn expired_requests_do_not_count_toward_the_caps() {
    let fx = Fx::new();
    for _ in 0..3 {
        start_with(&fx, MOBILE, None, None, &lan("10.0.0.7")).unwrap();
    }
    fx.advance(11 * 60);
    start_with(&fx, MOBILE, None, None, &lan("10.0.0.7")).unwrap();
}

/// Web 975270160 (docs/mobile.md section 8): over plain HTTP a device on a
/// public address is refused, and so is a proxy the app cannot place; the
/// built-in tunnel is TLS.
#[tokio::test]
async fn plain_http_from_outside_the_local_network_is_refused() {
    let fx = Fx::new();
    let e = start_with(&fx, MOBILE, None, None, &lan("49.36.12.7")).unwrap_err();
    assert_eq!(
        (e.error, e.description),
        ("invalid_request", HTTPS_REQUIRED)
    );
    let foreign_proxy = Peer::new(crate::server::source::Source::Tunnel, false);
    assert_eq!(
        start_with(&fx, MOBILE, None, None, &foreign_proxy)
            .unwrap_err()
            .error,
        "invalid_request"
    );
    start_with(&fx, MOBILE, None, None, &tunnel()).unwrap();
}

/// Web test/test_device_auth_grants.py::test_a_new_sign_in_request_runs_the_retention
#[tokio::test]
async fn a_new_sign_in_request_runs_the_retention() {
    let fx = Fx::new();
    let old = start_with(&fx, MOBILE, None, None, &local()).unwrap();
    fx.advance(86_400 + 1);
    start_with(&fx, MOBILE, None, None, &local()).unwrap();
    let digest = codes::digest(fx.ctx(), &old.device_code).unwrap();
    assert!(store::requests::by_device_code(&fx.conn(), &digest)
        .unwrap()
        .is_none());
}

/// Design revision M3: a lookup or write that fails is a server error, or
/// "not ready" when OpenAlgo locked meanwhile, never an OAuth refusal.
#[tokio::test]
async fn a_store_that_fails_is_a_server_error() {
    let fx = Fx::new();
    fx.conn()
        .execute_batch("ALTER TABLE device_authorizations RENAME TO gone")
        .unwrap();
    let e = start_with(&fx, MOBILE, None, None, &local()).unwrap_err();
    assert_eq!((e.error, e.status), ("server_error", 500));
    fx.ctx().security.lock();
    let e = start_with(&fx, MOBILE, None, None, &local()).unwrap_err();
    assert_eq!((e.error, e.status), ("server_not_ready", 404));
}
