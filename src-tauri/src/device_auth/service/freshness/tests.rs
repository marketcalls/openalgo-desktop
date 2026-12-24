use super::*;
use crate::device_auth::tests::{lan, local, Fx, PASSWORD, USER};
use crate::services::auth_service::AuthService;
use chrono::Duration as Span;

fn session(fx: &Fx) -> String {
    let s = fx.ctx().sessions.create(fx.ctx().now());
    fx.ctx()
        .sessions
        .update(&s.id, |x| x.user = Some(USER.into()));
    s.id
}

fn stamp(fx: &Fx, id: &str) -> Option<DateTime<Utc>> {
    fx.ctx()
        .sessions
        .get(id, fx.ctx().now())
        .unwrap()
        .password_verified_at
}

fn confirm(
    fx: &Fx,
    id: &str,
    source: Source,
    password: &str,
    code: Option<&str>,
) -> std::result::Result<(), ConfirmRefusal> {
    confirm_password(
        fx.ctx(),
        &Confirm {
            session_id: id,
            username: USER,
            source,
            address: "127.0.0.1",
            password: Some(password),
            totp_code: code,
        },
    )
    .unwrap()
}

fn audit_rows(fx: &Fx, event: &str) -> Vec<serde_json::Value> {
    let c = fx.ctx().logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT fields FROM device_auth_audit WHERE event = ?1 ORDER BY id")
        .unwrap();
    st.query_map([event], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|f| serde_json::from_str(&f.unwrap()).unwrap())
        .collect()
}

fn two_factor_for_login(fx: &Fx) -> String {
    let id = AuthService::user_id(fx.ctx(), USER).unwrap().unwrap();
    AuthService::set_two_factor(
        fx.ctx(),
        id,
        user::TwoFactorFlags {
            enabled: true,
            login: true,
            password_reset: false,
            mcp: false,
        },
    )
    .unwrap();
    let (_, secret) = AuthService::profile(fx.ctx(), USER).unwrap().unwrap();
    let now = fx.ctx().now().timestamp() as u64;
    crate::security::totp::generate(secret.unwrap().expose(), now).unwrap()
}

/// Web test/test_device_auth_freshness.py::test_a_stamp_is_fresh_for_ten_minutes,
/// test_a_session_from_before_the_upgrade_is_not_fresh and
/// test_a_stamp_from_the_future_is_not_fresh
#[test]
fn a_stamp_is_fresh_for_ten_minutes() {
    let now = Utc::now();
    let mut s = WebSession::default();
    assert!(
        !password_is_fresh(&s, now),
        "a session from before the upgrade"
    );
    s.password_verified_at = Some(now);
    assert!(password_is_fresh(&s, now));
    assert!(password_is_fresh(&s, now + Span::seconds(FRESH_SECONDS)));
    assert!(!password_is_fresh(
        &s,
        now + Span::seconds(FRESH_SECONDS + 1)
    ));
    assert!(
        password_is_fresh(&s, now - Span::seconds(60)),
        "a clock set back a little"
    );
    assert!(
        !password_is_fresh(&s, now - Span::hours(1)),
        "a stamp from the future"
    );
}

/// Web test/test_device_auth_freshness.py::test_the_right_password_stamps_the_session
#[tokio::test]
async fn the_right_password_stamps_the_session() {
    let fx = Fx::new();
    let id = session(&fx);
    assert_eq!(confirm(&fx, &id, Source::Local, PASSWORD, None), Ok(()));
    assert_eq!(stamp(&fx, &id), Some(fx.ctx().now()));
    let ok = audit_rows(&fx, "reauth.ok");
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0]["user"], USER);
    assert!(!ok[0].to_string().contains(PASSWORD));
}

/// Web test/test_device_auth_freshness.py::test_the_authenticator_code_is_asked_only_when_two_factor_is_on_for_login
/// and test_a_wrong_authenticator_code_is_a_failure
#[tokio::test]
async fn the_authenticator_code_is_asked_only_when_two_factor_is_on_for_login() {
    let fx = Fx::new();
    let id = session(&fx);
    let code = two_factor_for_login(&fx);
    assert_eq!(
        confirm(&fx, &id, Source::Local, PASSWORD, None),
        Err(ConfirmRefusal::TotpRequired)
    );
    assert_eq!(stamp(&fx, &id), None);
    assert!(
        audit_rows(&fx, "reauth.failed").is_empty(),
        "nothing was checked"
    );
    assert_eq!(
        confirm(&fx, &id, Source::Local, PASSWORD, Some("000000")),
        Err(ConfirmRefusal::Wrong { with_code: true })
    );
    assert_eq!(
        confirm(&fx, &id, Source::Local, PASSWORD, Some(&code)),
        Ok(())
    );
    assert!(stamp(&fx, &id).is_some());
}

/// Web test/test_device_auth_freshness.py::test_a_wrong_password_is_a_failure
/// and test_a_missing_or_malformed_password_is_a_failure
#[tokio::test]
async fn a_wrong_or_missing_password_is_a_failure() {
    let fx = Fx::new();
    let id = session(&fx);
    for wrong in ["nope", ""] {
        assert_eq!(
            confirm(&fx, &id, Source::Local, wrong, None),
            Err(ConfirmRefusal::Wrong { with_code: false })
        );
    }
    assert_eq!(stamp(&fx, &id), None);
    let failed = audit_rows(&fx, "reauth.failed");
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0]["user"], USER);
    assert_eq!(failed[1]["failures_in_window"], 2);
    assert!(!serde_json::Value::Array(failed)
        .to_string()
        .contains("nope"));
}

/// Web test/test_device_auth_freshness.py::test_the_fifth_failure_locks_approvals_for_fifteen_minutes
/// (Desktop: per source, design revision M5)
#[tokio::test]
async fn the_fifth_failure_locks_approvals_from_that_source() {
    let fx = Fx::new();
    let id = session(&fx);
    for _ in 0..4 {
        assert!(matches!(
            confirm(&fx, &id, Source::Local, "nope", None),
            Err(ConfirmRefusal::Wrong { .. })
        ));
    }
    let approvals = &fx.ctx().device_auth.approvals;
    assert!(!approvals.is_locked(SignInSource::Local, Instant::now()));
    assert_eq!(
        confirm(&fx, &id, Source::Local, "nope", None),
        Err(ConfirmRefusal::Locked)
    );
    assert!(approvals.is_locked(SignInSource::Local, Instant::now()));
    let failed = audit_rows(&fx, "reauth.failed");
    let counts: Vec<_> = failed
        .iter()
        .map(|f| f["failures_in_window"].clone())
        .collect();
    assert_eq!(counts, [1, 2, 3, 4, 5].map(serde_json::Value::from));
    assert_eq!(failed[4]["locked"], true);
    // Locked even with the right password, and nothing is stamped. The
    // fifth wrong answer also spent the session's own budget, so the
    // session was ended (desktop, security audit 2026-12-21, M5).
    assert_eq!(
        confirm(&fx, &id, Source::Local, PASSWORD, None),
        Err(ConfirmRefusal::Locked)
    );
    assert!(fx.ctx().sessions.get(&id, fx.ctx().now()).is_none());
    let id = session(&fx);
    // A device on the network never locks this computer out (G5).
    let lan_ip: std::net::IpAddr = "192.168.1.23".parse().unwrap();
    assert!(!approvals.is_locked(
        crate::server::middleware::sign_in_source(Source::Lan(lan_ip)),
        Instant::now()
    ));
    assert_eq!(
        confirm(&fx, &id, Source::Lan(lan_ip), PASSWORD, None),
        Ok(())
    );
}

/// The lock lasts fifteen minutes; failures older than fifteen minutes do
/// not count (web test_failures_older_than_fifteen_minutes_do_not_count),
/// and a success starts the count again (test_a_success_starts_the_count_again).
#[test]
fn the_lock_window_and_its_end() {
    let locks = ApprovalLocks::default();
    let source = SignInSource::Tunnel;
    let t0 = Instant::now();
    for i in 0..4u64 {
        let c = locks.claim(source, t0 + Duration::from_secs(i)).unwrap();
        assert!(!locks.failed(&c, t0 + Duration::from_secs(i)).1);
    }
    let later = t0 + FAILURE_WINDOW + Duration::from_secs(5);
    let c = locks.claim(source, later).unwrap();
    assert_eq!(
        locks.failed(&c, later),
        (1, false),
        "the old four no longer count"
    );
    for _ in 0..4 {
        let c = locks.claim(source, later).unwrap();
        locks.failed(&c, later);
    }
    assert!(locks.is_locked(source, later));
    assert!(locks
        .claim(source, later + LOCK - Duration::from_secs(1))
        .is_none());
    assert!(!locks.is_locked(source, later + LOCK));
    let c = locks.claim(source, later + LOCK).unwrap();
    assert!(locks.succeeded(&c, later + LOCK));
    assert!(locks.is_empty());
}

/// Design revision M5: an entry still counting is never dropped to make
/// room; past 1,024 network sources new ones share the overflow budget.
#[test]
fn a_counting_entry_is_never_dropped() {
    let locks = ApprovalLocks::default();
    let now = Instant::now();
    for i in 0..(NETWORK_SOURCES as u32 + 3) {
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::from(0x0a00_0000 + i));
        let c = locks.claim(SignInSource::Network(ip), now).unwrap();
        locks.failed(&c, now);
    }
    assert_eq!(
        locks.len(),
        NETWORK_SOURCES + 1,
        "the cap plus the overflow entry"
    );
}

/// Design revision M5: parallel wrong confirmations cannot all be checked:
/// each is claimed under the lock that checks the budget, before the
/// password.
#[tokio::test]
async fn parallel_wrong_confirmations_check_at_most_five_passwords() {
    let fx = Fx::new();
    let id = session(&fx);
    let ctx = fx.t.ctx.clone();
    std::thread::scope(|s| {
        for _ in 0..12 {
            let (ctx, id) = (&ctx, &id);
            s.spawn(move || {
                confirm_password(
                    ctx,
                    &Confirm {
                        session_id: id,
                        username: USER,
                        source: Source::Local,
                        address: "127.0.0.1",
                        password: Some("nope"),
                        totp_code: None,
                    },
                )
                .unwrap()
            });
        }
    });
    let checked = audit_rows(&fx, "reauth.failed")
        .iter()
        .filter(|f| f.get("checked") != Some(&serde_json::Value::Bool(false)))
        .count();
    assert!(
        checked <= MAX_FAILURES,
        "{} passwords were checked",
        checked
    );
}

/// Design 2.9: each confirmation also spends this source's ordinary
/// sign-in budget, so the route is no faster a password oracle than
/// the sign-in.
#[tokio::test]
async fn a_confirmation_spends_the_sign_in_budget() {
    let fx = Fx::new();
    let id = session(&fx);
    for _ in 0..crate::server::ratelimit::BACKOFF_FREE_FAILURES {
        let _ = confirm(&fx, &id, Source::Local, "nope", None);
    }
    let now = fx.ctx().limiter.now();
    fx.ctx()
        .limiter
        .backoff
        .claim(SignInSource::Local, now)
        .unwrap();
    assert!(
        fx.ctx()
            .limiter
            .backoff
            .claim(SignInSource::Local, now)
            .is_err(),
        "the five confirmations were counted as sign-in failures"
    );
}

/// Security audit 2026-12-21, M5: strangers who spent the account's remote
/// sign-in budget do not keep the signed-in owner's confirmation from
/// being checked, from an address that never signed in before.
#[tokio::test]
async fn strangers_spending_the_accounts_budget_do_not_block_the_confirmation() {
    let fx = Fx::new();
    let id = session(&fx);
    let now = fx.ctx().limiter.now();
    for a in 0..20u8 {
        let stranger = SignInSource::Network(std::net::IpAddr::from([192, 168, 7, 100 + a]));
        for _ in 0..crate::server::ratelimit::BACKOFF_FREE_FAILURES {
            let _ = fx.ctx().limiter.backoff.claim(stranger, now);
        }
    }
    let another = SignInSource::Network(std::net::IpAddr::from([192, 168, 7, 250]));
    assert!(
        fx.ctx().limiter.backoff.claim(another, now).is_err(),
        "the account's budget is spent"
    );
    let owner = Source::Lan("192.168.1.30".parse().unwrap());
    assert_eq!(confirm(&fx, &id, owner, PASSWORD, None), Ok(()));
    assert!(stamp(&fx, &id).is_some());
}

/// Web test/test_device_auth_freshness.py::test_new_device_requests_do_not_reset_the_lock
#[tokio::test]
async fn new_device_requests_do_not_reset_the_lock() {
    let fx = Fx::new();
    let id = session(&fx);
    for _ in 0..MAX_FAILURES {
        let _ = confirm(&fx, &id, Source::Local, "nope", None);
    }
    for _ in 0..3 {
        fx.start(&local(), None);
    }
    fx.start(&lan("192.168.1.23"), None);
    assert_eq!(
        confirm(&fx, &id, Source::Local, PASSWORD, None),
        Err(ConfirmRefusal::Locked)
    );
}

/// Web test/test_device_auth_freshness.py::test_nothing_here_changes_totp_verified_at
#[tokio::test]
async fn nothing_here_changes_totp_verified_at() {
    let fx = Fx::new();
    let id = session(&fx);
    let at = fx.ctx().now() - Span::hours(1);
    fx.ctx()
        .sessions
        .update(&id, |x| x.totp_verified_at = Some(at));
    let _ = confirm(&fx, &id, Source::Local, PASSWORD, None);
    let _ = confirm(&fx, &id, Source::Local, "nope", None);
    let s = fx.ctx().sessions.get(&id, fx.ctx().now()).unwrap();
    assert_eq!(s.totp_verified_at, Some(at));
}

/// A stolen session cookie gets no more guesses from more addresses: the
/// session's own budget ends it after `SESSION_CHECK_FAILURES` wrong
/// answers, wherever they came from, while the owner's own session still
/// confirms (security audit 2026-12-21, M5).
#[tokio::test]
async fn a_stolen_session_is_signed_out_after_its_own_budget() {
    use crate::server::session_checks::SESSION_CHECK_FAILURES;
    let fx = Fx::new();
    let stolen = session(&fx);
    let owner = session(&fx);
    for n in 0..SESSION_CHECK_FAILURES {
        let thief = Source::Lan(std::net::IpAddr::from([192, 168, 9, 10 + n as u8]));
        let answer = confirm(&fx, &stolen, thief, "guess", None);
        if n + 1 < SESSION_CHECK_FAILURES {
            assert_eq!(answer, Err(ConfirmRefusal::Wrong { with_code: false }));
        } else {
            assert_eq!(answer, Err(ConfirmRefusal::SignedOut));
        }
    }
    assert!(fx.ctx().sessions.get(&stolen, fx.ctx().now()).is_none());
    // Even the right password from a fresh address is refused: whoever
    // holds that cookie signs in again.
    let elsewhere = Source::Lan("192.168.9.200".parse().unwrap());
    assert_eq!(
        confirm(&fx, &stolen, elsewhere, PASSWORD, None),
        Err(ConfirmRefusal::SignedOut)
    );
    let at_home = Source::Lan("192.168.1.30".parse().unwrap());
    assert_eq!(confirm(&fx, &owner, at_home, PASSWORD, None), Ok(()));
    assert!(stamp(&fx, &owner).is_some());
}
