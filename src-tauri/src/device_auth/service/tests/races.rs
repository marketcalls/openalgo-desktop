//! Races, landed where they bite (web test_gthread_device_auth_races.py):
//! threads on one file database, released together by a barrier, or a
//! competing writer run between a read and the write that depends on it.
//! Every decision is a compare-and-set in a `BEGIN IMMEDIATE` transaction,
//! so one caller wins and the other decides on what the winner wrote.

use super::*;
use crate::device_auth::service::devices::live_grant;
use crate::device_auth::store;
use crate::device_auth::tests::USER;
use std::sync::Barrier;
use std::time::Instant;

fn live_refresh_tokens(fx: &Fx, device_id: &str) -> i64 {
    let id = fx.grant(device_id).id;
    fx.conn()
        .query_row(
            "SELECT COUNT(*) FROM device_refresh_tokens WHERE grant_id = ?1 AND revoked_at IS NULL",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

/// Web test/test_gthread_device_auth_races.py::test_two_polls_of_one_approved_code
#[tokio::test]
async fn two_polls_of_one_approved_code() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    fx.approve(&s.user_code, &["read:market"]);
    // Two polls inside one interval would be slowed down before the claim;
    // this race is about the claim.
    fx.conn()
        .execute_batch("UPDATE device_authorizations SET interval_seconds = -1")
        .unwrap();
    let ctx = fx.t.ctx.clone();
    let barrier = Barrier::new(2);
    let results: Vec<_> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..2)
            .map(|_| {
                sc.spawn(|| {
                    barrier.wait();
                    poll::poll(&ctx, &s.device_code, MOBILE, &local(), &mut admit_all)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let loser = results.iter().find_map(|r| r.as_ref().err()).unwrap();
    assert_eq!(loser.error, "invalid_grant");
    let grants: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(grants, 1);
}

/// Web test/test_gthread_device_auth_races.py::test_two_refreshes_of_one_current_token
#[tokio::test]
async fn two_refreshes_of_one_current_token() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let ctx = fx.t.ctx.clone();
    let barrier = Barrier::new(2);
    let ok = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..2)
            .map(|_| {
                sc.spawn(|| {
                    barrier.wait();
                    refresh::refresh(
                        &ctx,
                        &refresh::Refresh {
                            refresh_token: &d.refresh_token,
                            client_id: MOBILE,
                            scope: None,
                        },
                        &local(),
                        &mut admit_all,
                    )
                    .is_ok()
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count()
    });
    assert_eq!(ok, 2, "the second refresh gets the retry grace");
    // One live successor: the second got the retry grace (which supersedes
    // the first successor), never two live chains.
    assert_eq!(live_refresh_tokens(&fx, &d.device_id), 1);
    let graces: i64 = fx
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM device_refresh_tokens WHERE grace_used_at IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(graces <= 1);
}

/// Web test/test_gthread_device_auth_races.py::test_a_sign_out_during_the_cache_fill:
/// a load that read the device before a sign-out committed is never stored.
#[tokio::test]
async fn a_sign_out_during_the_cache_fill() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let cache = &fx.ctx().device_auth.grants;
    cache.clear();
    let (hit, generation) = cache.get_with_generation(&d.device_id, Instant::now());
    assert!(hit.is_none());
    let row = store::grants::by_public_id(&fx.conn(), &d.device_id).unwrap();
    assert!(
        row.is_some_and(|g| g.revoked_at.is_none()),
        "read before the sign-out"
    );
    sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap();
    let stale = live_grant(fx.ctx(), &d.device_id).unwrap();
    assert_eq!(stale, None);
    // The overlapping fill is refused by the generation the sign-out moved.
    assert!(!cache.fill(d.device_id.clone(), None, generation, Instant::now()));
    assert_eq!(live_grant(fx.ctx(), &d.device_id).unwrap(), None);
}

/// Web test/test_gthread_device_auth_races.py::test_a_sign_out_between_a_refreshs_lookup_and_its_claim:
/// the refresh's lookup ran, then the device was signed out; the refresh
/// decides inside its own transaction and refuses.
#[tokio::test]
async fn a_sign_out_between_a_refreshs_lookup_and_its_claim() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let mut signed_out = false;
    let mut admit = |_: CredentialWindow<'_>| {
        // The credential was found (the lookup ran); the sign-out lands
        // before the refresh's transaction.
        signed_out = sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap();
        true
    };
    let r = refresh::Refresh {
        refresh_token: &d.refresh_token,
        client_id: MOBILE,
        scope: None,
    };
    let e = refresh::refresh(fx.ctx(), &r, &local(), &mut admit).unwrap_err();
    assert!(signed_out);
    assert_eq!(e.error, "invalid_grant");
    assert_eq!(live_refresh_tokens(&fx, &d.device_id), 0);
}

/// Web test/test_gthread_device_auth_races.py::test_an_approval_and_a_deny_at_once
#[tokio::test]
async fn an_approval_and_a_deny_at_once() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    let ctx = fx.t.ctx.clone();
    let barrier = Barrier::new(2);
    let scopes = serde_json::json!(["read:market"]);
    let (approved, denied) = std::thread::scope(|sc| {
        let a = sc.spawn(|| {
            barrier.wait();
            approval::approve_request(
                &ctx,
                &approval::Approve {
                    user_code: &s.user_code,
                    scopes: &scopes,
                    typed_code: None,
                    username: USER,
                    peer: &local(),
                    password_fresh: true,
                },
            )
            .unwrap()
            .is_ok()
        });
        let d = sc.spawn(|| {
            barrier.wait();
            approval::deny_request(&ctx, &s.user_code, &local()).unwrap()
        });
        (a.join().unwrap(), d.join().unwrap())
    });
    assert!(approved != denied, "exactly one decision wins");
    let digest = crate::device_auth::codes::digest(fx.ctx(), &s.device_code).unwrap();
    let status = store::requests::by_device_code(&fx.conn(), &digest)
        .unwrap()
        .unwrap()
        .status;
    assert_eq!(status == "approved", approved);
}

/// Web test/test_device_auth_password_signout.py::test_an_approval_landing_after_the_sign_out_read_the_requests_is_refused,
/// at Desktop's scale: an approval whose claim landed just before a sign-out
/// of every device is denied by it, and its device never signs in.
#[tokio::test]
async fn an_approval_just_before_sign_out_all_is_refused() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    fx.approve(&s.user_code, &["read:market"]);
    sign_out::sign_out_all(fx.ctx(), USER, "password_changed", false).unwrap();
    assert_eq!(fx.poll(&s.device_code).unwrap_err().error, "access_denied");
    let grants: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(grants, 0);
}
