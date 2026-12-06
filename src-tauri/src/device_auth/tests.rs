//! The shared fixture of device sign-in's tests, and the tests of
//! readiness and the change notifier.

use super::network::Peer;
use super::service::{
    self, approval, poll, refresh, start, CredentialWindow, DeviceFlowError, TokenResponse,
};
use super::*;
use crate::server::source::Source;
use crate::services::auth_service::AuthService;
use crate::state::testing::TestCtx;
use serde_json::json;

pub(crate) const USER: &str = "trader";
pub(crate) const PASSWORD: &str = "Secret@123";
pub(crate) const MOBILE: &str = "openalgo-mobile";

/// A context with the one account, unlocked, its API key made.
pub(crate) struct Fx {
    pub t: TestCtx,
}

pub(crate) fn local() -> Peer {
    Peer::new(Source::Local, false)
}

pub(crate) fn lan(ip: &str) -> Peer {
    Peer::new(Source::Lan(ip.parse().unwrap()), false)
}

pub(crate) fn tunnel() -> Peer {
    Peer::new(Source::Tunnel, true)
}

fn admit_all(_: CredentialWindow<'_>) -> bool {
    true
}

impl Fx {
    /// Device sign-in off, as after the upgrade.
    pub(crate) fn off() -> Fx {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        AuthService::setup(&t.ctx, USER, "trader@example.com", PASSWORD).unwrap();
        Fx { t }
    }

    /// Device sign-in on.
    pub(crate) fn new() -> Fx {
        let fx = Fx::off();
        settings::change(fx.ctx(), &json!({"enabled": true}), USER).unwrap();
        fx
    }

    pub(crate) fn ctx(&self) -> &AppState {
        &self.t.ctx
    }

    pub(crate) fn advance(&self, seconds: i64) {
        self.t.clock.advance(chrono::Duration::seconds(seconds));
    }

    pub(crate) fn now(&self) -> i64 {
        self.ctx().now().timestamp()
    }

    pub(crate) fn conn(&self) -> crate::db::sqlite::DbConn {
        self.ctx().sqlite.conn().unwrap()
    }

    /// A sign-in request from `peer` for `scope` (the client's defaults
    /// when `None`).
    pub(crate) fn start(&self, peer: &Peer, scope: Option<&str>) -> start::AuthorizationStart {
        self.try_start(peer, scope).unwrap()
    }

    pub(crate) fn try_start(
        &self,
        peer: &Peer,
        scope: Option<&str>,
    ) -> std::result::Result<start::AuthorizationStart, DeviceFlowError> {
        start::start_authorization(
            self.ctx(),
            &start::StartRequest {
                client_id: Some(MOBILE),
                scope,
                device_name: Some("Pixel 9"),
                peer,
                host: "192.168.1.20:5000",
                user_agent: Some("OpenAlgoMobile/1.0"),
            },
        )
    }

    /// Approve from this computer with a fresh password.
    pub(crate) fn approve(&self, user_code: &str, scopes: &[&str]) {
        self.try_approve(user_code, &json!(scopes), &local(), None)
            .unwrap()
            .unwrap();
    }

    pub(crate) fn try_approve(
        &self,
        user_code: &str,
        scopes: &serde_json::Value,
        peer: &Peer,
        typed_code: Option<&str>,
    ) -> Result<std::result::Result<(), approval::Refusal>> {
        approval::approve_request(
            self.ctx(),
            &approval::Approve {
                user_code,
                scopes,
                typed_code,
                username: USER,
                peer,
                password_fresh: true,
            },
        )
    }

    pub(crate) fn poll(
        &self,
        device_code: &str,
    ) -> std::result::Result<TokenResponse, DeviceFlowError> {
        poll::poll(self.ctx(), device_code, MOBILE, &local(), &mut admit_all)
    }

    pub(crate) fn refresh(
        &self,
        token: &str,
        scope: Option<&str>,
    ) -> std::result::Result<TokenResponse, DeviceFlowError> {
        self.refresh_as(token, MOBILE, scope)
    }

    pub(crate) fn refresh_as(
        &self,
        token: &str,
        client_id: &str,
        scope: Option<&str>,
    ) -> std::result::Result<TokenResponse, DeviceFlowError> {
        refresh::refresh(
            self.ctx(),
            &refresh::Refresh {
                refresh_token: token,
                client_id,
                scope,
            },
            &local(),
            &mut admit_all,
        )
    }

    /// A device signed in with `scopes`, through the real flow.
    pub(crate) fn device(&self, scopes: &[&str]) -> TokenResponse {
        let s = self.start(&local(), Some(&scopes.join(" ")));
        self.approve(&s.user_code, scopes);
        self.poll(&s.device_code).unwrap()
    }

    /// The grant row of a device.
    pub(crate) fn grant(&self, device_id: &str) -> store::grants::GrantRow {
        store::grants::by_public_id(&self.conn(), device_id)
            .unwrap()
            .unwrap()
    }
}

/// Web test/test_device_auth_catalogue.py::test_nothing_stored_is_off_with_trading_allowed
#[tokio::test]
async fn nothing_stored_is_off_with_trading_allowed() {
    let fx = Fx::off();
    let s = settings::current(fx.ctx());
    assert!(!s.enabled);
    assert!(s.write_enabled);
    assert_eq!(readiness(fx.ctx()), Readiness::TurnedOff);
}

/// Web test/test_device_auth_catalogue.py::test_ready_when_on_with_a_long_pepper
#[tokio::test]
async fn ready_when_on_and_unlocked() {
    let fx = Fx::new();
    assert_eq!(readiness(fx.ctx()), Readiness::On);
    assert_eq!(readiness(fx.ctx()).reason(), None);
}

/// Web test/test_device_auth_catalogue.py::test_turned_off_wins_over_everything
#[tokio::test]
async fn turned_off_wins_over_everything() {
    let fx = Fx::off();
    fx.ctx().security.lock();
    *fx.ctx().device_auth.prepared.lock() = Prepared::Failed(Instant::now());
    assert_eq!(readiness(fx.ctx()), Readiness::TurnedOff);
    assert_eq!(readiness(fx.ctx()).reason(), Some("turned_off"));
}

/// Desktop (KEY-01): while OpenAlgo is locked nothing can be checked, so
/// device sign-in is not ready, and nobody is signed out.
#[tokio::test]
async fn locked_is_not_ready_and_signs_nobody_out() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    fx.ctx().security.lock();
    assert_eq!(readiness(fx.ctx()), Readiness::NotReady(NotReady::Locked));
    assert_eq!(readiness(fx.ctx()).reason(), Some("server_not_ready"));
    assert!(fx.grant(&d.device_id).revoked_at.is_none());
}

/// Web test/test_device_auth_catalogue.py::test_a_failed_preparation_is_not_ready_until_one_succeeds
/// (design revision M9: tried again on use at most once a minute).
#[tokio::test]
async fn a_failed_preparation_is_not_ready_until_one_succeeds() {
    let fx = Fx::new();
    mark_not_prepared(fx.ctx(), &AppError::Internal("test".into()));
    assert_eq!(
        readiness(fx.ctx()),
        Readiness::NotReady(NotReady::NotPrepared)
    );
    *fx.ctx().device_auth.prepared.lock() =
        Prepared::Failed(Instant::now() - PREPARE_RETRY - Duration::from_secs(1));
    assert_eq!(
        readiness(fx.ctx()),
        Readiness::On,
        "a minute later, use retries"
    );
    prepare(fx.ctx()).unwrap();
    assert_eq!(*fx.ctx().device_auth.prepared.lock(), Prepared::Ready);
}

/// Design revision R2.9: the helper chart sync's device cases sign in with
/// turns device sign-in on and returns a device whose tokens work.
#[tokio::test]
async fn the_test_helper_signs_a_working_device_in() {
    let fx = Fx::off();
    let d = testing::signed_in_device(fx.ctx(), &[Scope::ReadAccount, Scope::ReadMarket]).unwrap();
    assert_eq!(readiness(fx.ctx()), Readiness::On);
    let claims = tokens::verify(fx.ctx(), &d.access_token).unwrap();
    assert_eq!(
        (
            claims.sub.as_str(),
            claims.did.as_str(),
            claims.scope.as_str()
        ),
        (USER, d.device_id.as_str(), "read:market read:account")
    );
    let live = service::devices::live_grant(fx.ctx(), &d.device_id)
        .unwrap()
        .unwrap();
    assert_eq!(live.username, USER);
    assert!(fx.refresh(&d.refresh_token, None).is_ok());
}

/// Web test/test_device_auth_startup.py::test_retention_runs_at_startup_and_a_failure_there_leaves_it_on
/// (design revision M9): a retention failure is logged, never a preparation
/// failure.
#[tokio::test]
async fn a_retention_failure_is_not_a_preparation_failure() {
    let fx = Fx::new();
    fx.conn()
        .execute_batch("DROP TABLE device_authorizations")
        .unwrap();
    prepare(fx.ctx()).unwrap();
    assert_eq!(readiness(fx.ctx()), Readiness::On);
}

/// Web test/test_device_auth_revocation_bus.py::test_topic_and_payload, as
/// the in-process notifier: a sign-out moves it after its commit.
#[tokio::test]
async fn a_sign_out_moves_the_change_notifier_after_its_commit() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    assert!(service::sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap());
    assert!(rx.has_changed().unwrap());
    assert!(
        fx.grant(&d.device_id).revoked_at.is_some(),
        "committed first"
    );
}

/// Web test/test_device_auth_revocation_bus.py::test_nothing_to_announce_without_a_grant
#[tokio::test]
async fn signing_out_an_unknown_device_announces_nothing() {
    let fx = Fx::new();
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    assert!(!service::sign_out::sign_out(fx.ctx(), "nobody", "signed_out").unwrap());
    assert!(!rx.has_changed().unwrap());
}

/// Web test/test_device_auth_revocation_bus.py::test_a_publisher_failure_is_logged_and_returns_false:
/// a receiver that went away costs the sender nothing.
#[tokio::test]
async fn a_dropped_receiver_costs_nothing() {
    let fx = Fx::new();
    drop(fx.ctx().device_auth.changes());
    fx.ctx().device_auth.announce();
}

/// Design 3 and the KEY-01 cache rules: a logout (and every other caller
/// of `AuthService::clear_caches`) empties every cache, drops the signing
/// key, and announces.
#[tokio::test]
async fn clear_caches_empties_every_cache_drops_the_key_and_announces() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    service::devices::live_grant(fx.ctx(), &d.device_id).unwrap();
    service::devices::touch(fx.ctx(), &d.device_id, "127.0.0.1", "api");
    assert!(fx.ctx().device_auth.signing.read().is_some());
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    AuthService::clear_caches(fx.ctx());
    let da = &fx.ctx().device_auth;
    assert!(da.signing.read().is_none());
    assert!(da.grants.get(&d.device_id, Instant::now()).is_none());
    assert!(da.touched.get(&d.device_id, Instant::now()).is_none());
    assert!(da.settings.get(&(), Instant::now()).is_none());
    assert!(rx.has_changed().unwrap());
}

/// The approval lock is not a cache: a logout keeps it (design revision M5).
#[tokio::test]
async fn clearing_the_caches_keeps_the_approval_lock() {
    let fx = Fx::new();
    let source = crate::server::ratelimit::SignInSource::Local;
    for _ in 0..service::freshness::MAX_FAILURES {
        let c = fx
            .ctx()
            .device_auth
            .approvals
            .claim(source, Instant::now())
            .unwrap();
        fx.ctx().device_auth.approvals.failed(&c, Instant::now());
    }
    AuthService::clear_caches(fx.ctx());
    assert!(fx
        .ctx()
        .device_auth
        .approvals
        .is_locked(source, Instant::now()));
}
