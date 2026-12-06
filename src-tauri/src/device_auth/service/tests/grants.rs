//! The device's side: polling, the first tokens, refresh rotation, the
//! devices (web test_device_auth_requests.py polling cases and
//! test_device_auth_grants.py).

use super::*;
use crate::device_auth::service::devices::{list_devices, live_grant, touch};
use crate::device_auth::tests::USER;
use crate::device_auth::{codes, store, tokens, Scope};

fn tokens_of(fx: &Fx, device_id: &str) -> Vec<store::refresh_tokens::TokenRow> {
    let id = fx.grant(device_id).id;
    let c = fx.conn();
    let mut st = c
        .prepare("SELECT id FROM device_refresh_tokens WHERE grant_id = ?1 ORDER BY id")
        .unwrap();
    let ids: Vec<i64> = st
        .query_map([id], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    ids.into_iter()
        .map(|i| store::refresh_tokens::by_id(&c, i).unwrap().unwrap())
        .collect()
}

fn audit(fx: &Fx, event: &str) -> Vec<serde_json::Value> {
    let c = fx.ctx().logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT fields FROM device_auth_audit WHERE event = ?1 ORDER BY id")
        .unwrap();
    st.query_map([event], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|f| serde_json::from_str(&f.unwrap()).unwrap())
        .collect()
}

/// Web test/test_device_auth_requests.py::test_polling_before_approval_is_pending,
/// test_polling_too_soon_slows_down_and_caps_at_60 and
/// test_polling_after_the_interval_is_not_slowed
#[tokio::test]
async fn polling_pending_slow_down_and_its_cap() {
    let fx = Fx::new();
    let s = fx.start(&local(), None);
    assert_eq!(
        fx.poll(&s.device_code).unwrap_err().error,
        "authorization_pending"
    );
    let mut interval = 5;
    for _ in 0..12 {
        let e = fx.poll(&s.device_code).unwrap_err();
        interval = (interval + 5).min(60);
        assert_eq!((e.error, e.interval), ("slow_down", Some(interval)));
    }
    assert_eq!(interval, 60);
    fx.advance(60);
    assert_eq!(
        fx.poll(&s.device_code).unwrap_err().error,
        "authorization_pending"
    );
}

/// Web test/test_device_auth_requests.py::test_polling_after_expiry,
/// test_polling_after_deny and
/// test_polling_with_another_client_or_an_unknown_code
#[tokio::test]
async fn polling_after_expiry_deny_or_with_another_client() {
    let fx = Fx::new();
    let s = fx.start(&local(), None);
    fx.advance(601);
    assert_eq!(fx.poll(&s.device_code).unwrap_err().error, "expired_token");
    let other = poll::poll(
        fx.ctx(),
        &fx.start(&local(), None).device_code,
        "openalgo-tv",
        &local(),
        &mut admit_all,
    )
    .unwrap_err();
    assert_eq!(other.error, "invalid_grant");
    assert!(!other.unknown_credential);
    let long = "x".repeat(129);
    assert_eq!(fx.poll(&long).unwrap_err().error, "invalid_request");
    assert_eq!(fx.poll("").unwrap_err().error, "invalid_request");
}

/// Web test/test_device_auth_grants.py::test_polling_an_approved_request_returns_the_token_response
#[tokio::test]
async fn polling_an_approved_request_returns_the_token_response() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market read:account"));
    fx.approve(&s.user_code, &["read:market", "read:account"]);
    let body = fx.poll(&s.device_code).unwrap();
    let keys: Vec<String> = serde_json::to_value(&body)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys,
        [
            "access_token",
            "device_id",
            "expires_in",
            "refresh_token",
            "scope",
            "token_type"
        ]
    );
    assert_eq!((body.token_type, body.expires_in), ("Bearer", 900));
    assert!(body.refresh_token.starts_with("oadr_"));
    assert_eq!(body.scope, "read:market read:account");
    let claims = tokens::verify(fx.ctx(), &body.access_token).unwrap();
    assert_eq!(
        (claims.did.as_str(), claims.sub.as_str()),
        (body.device_id.as_str(), USER)
    );
    assert_eq!(claims.scope, "read:market read:account");
    let g = fx.grant(&body.device_id);
    assert_eq!(g.username, USER);
    assert_eq!(g.approved_ip.as_deref(), Some("127.0.0.1"));
    assert_eq!(g.absolute_expires_at, None);
    assert_eq!(g.expires_at, fx.now() + REFRESH_TTL);
    let ts = tokens_of(&fx, &body.device_id);
    assert_eq!(ts.len(), 1);
    let digest = codes::digest(fx.ctx(), &body.refresh_token).unwrap();
    assert_eq!(
        store::refresh_tokens::by_digest(&fx.conn(), &digest)
            .unwrap()
            .unwrap()
            .id,
        ts[0].id
    );
    let issued = audit(&fx, "token.issued");
    assert_eq!(issued[0]["device_id"], body.device_id.as_str());
    let all = fx
        .ctx()
        .logs
        .conn()
        .unwrap()
        .query_row(
            "SELECT group_concat(fields) FROM device_auth_audit",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    assert!(!all.contains(&body.refresh_token) && !all.contains(&body.access_token));
    // Collected once.
    fx.advance(5);
    assert_eq!(fx.poll(&s.device_code).unwrap_err().error, "invalid_grant");
    let n: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

/// Web test/test_device_auth_grants.py::test_refresh_rotates
#[tokio::test]
async fn refresh_rotates() {
    let fx = Fx::new();
    let first = fx.device(&["read:market"]);
    fx.advance(3 * 86_400);
    let second = fx.refresh(&first.refresh_token, None).unwrap();
    assert_ne!(second.refresh_token, first.refresh_token);
    assert_eq!(second.device_id, first.device_id);
    let ts = tokens_of(&fx, &first.device_id);
    let (old, new) = (&ts[0], &ts[1]);
    assert_eq!(old.revoke_reason.as_deref(), Some("rotated"));
    assert_eq!(old.used_at, Some(fx.now()));
    assert_eq!(new.parent_id, Some(old.id));
    assert_eq!(new.revoked_at, None);
    let g = fx.grant(&first.device_id);
    assert_eq!(g.expires_at, fx.now() + REFRESH_TTL);
    assert_eq!(g.last_refresh_at, Some(fx.now()));
    assert_eq!(g.last_used_via.as_deref(), Some("refresh"));
}

/// Web test/test_device_auth_grants.py::test_retry_grace_answers_once
#[tokio::test]
async fn retry_grace_answers_once() {
    let fx = Fx::new();
    let first = fx.device(&["read:market"]);
    fx.advance(20 * 60);
    let second = fx.refresh(&first.refresh_token, None).unwrap();
    fx.advance(30);
    let third = fx.refresh(&first.refresh_token, None).unwrap();
    assert!(
        third.refresh_token != first.refresh_token && third.refresh_token != second.refresh_token
    );
    let ts = tokens_of(&fx, &first.device_id);
    let (old, superseded, fresh) = (&ts[0], &ts[1], &ts[2]);
    assert_eq!(old.grace_used_at, Some(fx.now()));
    assert_eq!(superseded.revoke_reason.as_deref(), Some("superseded"));
    assert_eq!((fresh.parent_id, fresh.revoked_at), (Some(old.id), None));
    let graces: Vec<_> = audit(&fx, "token.refreshed")
        .iter()
        .map(|e| e["grace"].clone())
        .collect();
    assert_eq!(graces, [false, true].map(serde_json::Value::from));
    // The superseded successor no longer works and is treated as reuse.
    assert!(fx.refresh(&second.refresh_token, None).is_err());
    assert_eq!(
        fx.grant(&first.device_id).revoke_reason.as_deref(),
        Some("reuse_detected")
    );
}

/// Web test/test_device_auth_grants.py::test_a_second_presentation_within_the_grace_is_reuse
#[tokio::test]
async fn a_second_presentation_within_the_grace_is_reuse() {
    let fx = Fx::new();
    let first = fx.device(&["read:market"]);
    fx.refresh(&first.refresh_token, None).unwrap();
    fx.advance(10);
    fx.refresh(&first.refresh_token, None).unwrap();
    fx.advance(10);
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    let e = fx.refresh(&first.refresh_token, None).unwrap_err();
    assert_eq!((e.error, e.description), ("invalid_grant", NO_LONGER_VALID));
    let g = fx.grant(&first.device_id);
    assert_eq!(g.revoke_reason.as_deref(), Some("reuse_detected"));
    assert!(tokens_of(&fx, &first.device_id)
        .iter()
        .all(|t| t.revoked_at.is_some()));
    assert!(rx.has_changed().unwrap(), "the feed is told");
    assert_eq!(audit(&fx, "refresh.reuse_detected").len(), 1);
    assert_eq!(live_grant(fx.ctx(), &first.device_id).unwrap(), None);
}

/// Web test/test_device_auth_grants.py::test_another_client_cannot_use_the_grace
#[tokio::test]
async fn another_client_cannot_use_the_grace() {
    let fx = Fx::new();
    let first = fx.device(&["read:market"]);
    let second = fx.refresh(&first.refresh_token, None).unwrap();
    assert_eq!(
        fx.refresh_as(&first.refresh_token, "openalgo-tv", None)
            .unwrap_err()
            .error,
        "invalid_grant"
    );
    let g = fx.grant(&first.device_id);
    assert_eq!(g.revoked_at, None);
    assert_eq!(tokens_of(&fx, &first.device_id)[0].grace_used_at, None);
    fx.refresh(&second.refresh_token, None).unwrap();
}

/// Web test/test_device_auth_grants.py::test_reuse_after_the_successor_was_used
/// and test_reuse_after_61_seconds
#[tokio::test]
async fn reuse_after_the_successor_was_used_or_after_61_seconds() {
    for successor_used in [true, false] {
        let fx = Fx::new();
        let first = fx.device(&["read:market"]);
        let second = fx.refresh(&first.refresh_token, None).unwrap();
        if successor_used {
            fx.advance(5);
            fx.refresh(&second.refresh_token, None).unwrap();
        } else {
            fx.advance(61);
        }
        assert!(fx.refresh(&first.refresh_token, None).is_err());
        assert_eq!(
            fx.grant(&first.device_id).revoke_reason.as_deref(),
            Some("reuse_detected")
        );
    }
}

/// Web test/test_device_auth_grants.py::test_refresh_may_narrow_but_never_widen
#[tokio::test]
async fn refresh_may_narrow_but_never_widen() {
    let fx = Fx::new();
    let first = fx.device(&["read:market", "read:account"]);
    live_grant(fx.ctx(), &first.device_id).unwrap();
    let narrowed = fx
        .refresh(&first.refresh_token, Some("read:market"))
        .unwrap();
    assert_eq!(narrowed.scope, "read:market");
    assert_eq!(
        tokens::verify(fx.ctx(), &narrowed.access_token)
            .unwrap()
            .scope,
        "read:market"
    );
    assert_eq!(fx.grant(&first.device_id).scopes, "read:market");
    let live = live_grant(fx.ctx(), &first.device_id).unwrap().unwrap();
    assert_eq!(
        live.scopes.into_iter().collect::<Vec<_>>(),
        [Scope::ReadMarket],
        "the cache followed"
    );
    let e = fx
        .refresh(&narrowed.refresh_token, Some("read:market read:account"))
        .unwrap_err();
    assert_eq!(e.error, "invalid_scope");
    let e = fx
        .refresh(&narrowed.refresh_token, Some("admin"))
        .unwrap_err();
    assert_eq!(e.error, "invalid_scope");
    fx.refresh(&narrowed.refresh_token, Some("  ")).unwrap();
}

/// Web test/test_device_auth_grants.py::test_expired_refresh_token_is_invalid_grant
/// and test_revoked_grant_and_client_mismatch_are_invalid_grant
#[tokio::test]
async fn an_expired_token_or_a_signed_out_device_is_invalid_grant() {
    let fx = Fx::new();
    let a = fx.device(&["read:market"]);
    fx.advance(REFRESH_TTL + 1);
    assert_eq!(
        fx.refresh(&a.refresh_token, None).unwrap_err().error,
        "invalid_grant"
    );
    let fx = Fx::new();
    let b = fx.device(&["read:market"]);
    sign_out::sign_out(fx.ctx(), &b.device_id, "signed_out").unwrap();
    let e = fx.refresh(&b.refresh_token, None).unwrap_err();
    assert_eq!((e.error, e.unknown_credential), ("invalid_grant", false));
}

/// Web test/test_device_auth_grants.py::test_a_trading_grant_ends_after_90_days
/// and test_access_tokens_never_outlive_the_trading_period
#[tokio::test]
async fn a_trading_device_ends_after_90_days() {
    let fx = Fx::new();
    let d = fx.device(&["read:market", "write:orders"]);
    let end = fx.now() + TRADING_GRANT_LIFETIME;
    assert_eq!(fx.grant(&d.device_id).absolute_expires_at, Some(end));
    let mut token = d.refresh_token.clone();
    for _ in 0..3 {
        fx.advance(29 * 86_400);
        token = fx.refresh(&token, None).unwrap().refresh_token;
    }
    // 87 days in: the next access token stops at the 90th day, as does the
    // refresh token.
    fx.advance(2 * 86_400 + 86_000);
    let last = fx.refresh(&token, None).unwrap();
    assert_eq!(last.expires_in, end - fx.now());
    assert_eq!(fx.grant(&d.device_id).expires_at, end);
    fx.advance(400);
    let e = fx.refresh(&last.refresh_token, None).unwrap_err();
    assert_eq!(e.error, "invalid_grant");
    assert!(e.description.contains("Trading period ended"));
    assert_eq!(
        fx.grant(&d.device_id).revoke_reason.as_deref(),
        Some("trading_period_ended")
    );
}

/// Web test/test_device_auth_grants.py::test_live_grant_is_cached_and_owned,
/// test_live_grant_refuses_a_grant_past_its_trading_period, and design
/// revision M3 (d): a read that failed is an error and is not cached.
#[tokio::test]
async fn live_grant_is_cached_and_a_failed_read_is_an_error() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let live = live_grant(fx.ctx(), &d.device_id).unwrap().unwrap();
    assert_eq!(
        (live.username.as_str(), live.client_id.as_str()),
        (USER, MOBILE)
    );
    assert_eq!(live_grant(fx.ctx(), "nobody").unwrap(), None);
    assert_eq!(live_grant(fx.ctx(), &"x".repeat(65)).unwrap(), None);
    fx.ctx().device_auth.grants.clear();
    fx.conn()
        .execute_batch("ALTER TABLE device_grants RENAME TO gone")
        .unwrap();
    assert!(live_grant(fx.ctx(), &d.device_id).is_err());
    fx.conn()
        .execute_batch("ALTER TABLE gone RENAME TO device_grants")
        .unwrap();
    assert!(
        live_grant(fx.ctx(), &d.device_id).unwrap().is_some(),
        "nothing was cached"
    );
    let t = fx.device(&["write:orders"]);
    fx.advance(TRADING_GRANT_LIFETIME);
    assert_eq!(live_grant(fx.ctx(), &t.device_id).unwrap(), None);
}

/// Web test/test_device_auth_grants.py::test_touch_writes_at_most_once_a_minute
#[tokio::test]
async fn touch_writes_at_most_once_a_minute() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    touch(fx.ctx(), &d.device_id, "192.168.1.23", "api");
    let first = fx.now();
    fx.advance(30);
    touch(fx.ctx(), &d.device_id, "192.168.1.99", "ws");
    let g = fx.grant(&d.device_id);
    assert_eq!(g.last_used_at, Some(first));
    assert_eq!(g.last_used_ip.as_deref(), Some("192.168.1.23"));
    fx.advance(31);
    touch(fx.ctx(), &d.device_id, "192.168.1.99", "ws");
    let g = fx.grant(&d.device_id);
    assert_eq!(
        (g.last_used_ip.as_deref(), g.last_used_via.as_deref()),
        (Some("192.168.1.99"), Some("ws"))
    );
}

/// Web test/test_device_auth_grants.py::test_list_devices and
/// test_a_lapsed_device_is_listed_as_lapsed
#[tokio::test]
async fn list_devices_active_and_recent() {
    let fx = Fx::new();
    let a = fx.device(&["read:market", "write:orders"]);
    let b = fx.device(&["read:market"]);
    let c = fx.device(&["read:account"]);
    sign_out::sign_out(fx.ctx(), &b.device_id, "signed_out").unwrap();
    fx.conn()
        .execute(
            "UPDATE device_grants SET expires_at = ?1 WHERE public_id = ?2",
            rusqlite::params![fx.now() - 1, c.device_id],
        )
        .unwrap();
    let list = list_devices(fx.ctx(), USER).unwrap();
    assert_eq!(list.active.len(), 1);
    let row = &list.active[0];
    assert_eq!(row.device_id, a.device_id);
    assert_eq!(row.scopes, ["read:market", "write:orders"]);
    assert_eq!(row.scope_labels, ["Market data", "Trading"]);
    assert!(row.new);
    assert!(row.trading_ends_at.is_some());
    assert!(row
        .approved_at
        .as_deref()
        .is_some_and(|t| t.ends_with('Z') && t.len() == 20));
    let reasons: std::collections::BTreeMap<_, _> = list
        .recent
        .iter()
        .map(|r| (r.device_id.clone(), (r.reason.clone(), r.new)))
        .collect();
    assert_eq!(reasons[&b.device_id], (Some("signed_out".into()), false));
    assert_eq!(reasons[&c.device_id], (Some("lapsed".into()), false));
    let json = serde_json::to_value(&list.active[0]).unwrap();
    assert!(json.get("ended_at").is_none() && json.get("reason").is_none());
    fx.advance(31 * 86_400);
    assert!(list_devices(fx.ctx(), USER)
        .unwrap()
        .recent
        .iter()
        .all(|r| r.device_id != b.device_id));
}
