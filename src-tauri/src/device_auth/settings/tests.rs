use super::*;
use crate::device_auth::tests::{Fx, USER};
use crate::device_auth::{readiness, NotReady, Readiness};

fn audit_events(ctx: &AppState, event: &str) -> Vec<Value> {
    let c = ctx.logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT fields FROM device_auth_audit WHERE event = ?1 ORDER BY id")
        .unwrap();
    st.query_map([event], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|f| serde_json::from_str(&f.unwrap()).unwrap())
        .collect()
}

fn signing_keys(ctx: &AppState) -> i64 {
    ctx.sqlite
        .conn()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM device_signing_keys", [], |r| r.get(0))
        .unwrap()
}

/// Web test/test_device_auth_settings.py::test_a_fresh_database_has_it_off_with_trading_allowed
#[tokio::test]
async fn a_fresh_database_has_it_off_with_trading_allowed() {
    let fx = Fx::off();
    assert_eq!(current(fx.ctx()), DeviceSettings::default());
    assert!(!current(fx.ctx()).enabled);
    assert!(current(fx.ctx()).write_enabled);
    let rows: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_auth_settings", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(rows, 0, "the table is created empty");
}

/// Web test/test_device_auth_settings.py::test_an_unreadable_database_is_off_logged_once_and_never_cached
#[tokio::test]
async fn an_unreadable_table_is_off_and_never_cached() {
    let fx = Fx::new();
    fx.ctx().device_auth.settings.clear();
    fx.conn()
        .execute_batch("ALTER TABLE device_auth_settings RENAME TO gone")
        .unwrap();
    assert!(!current(fx.ctx()).enabled);
    assert_eq!(read(fx.ctx()), None);
    fx.conn()
        .execute_batch("ALTER TABLE gone RENAME TO device_auth_settings")
        .unwrap();
    assert!(
        current(fx.ctx()).enabled,
        "nothing from the failure was cached"
    );
}

/// Web test/test_device_auth_settings.py::test_a_save_here_is_read_at_once
#[tokio::test]
async fn a_save_here_is_read_at_once() {
    let fx = Fx::off();
    assert!(!current(fx.ctx()).enabled);
    change(fx.ctx(), &json!({"enabled": true}), USER).unwrap();
    assert!(current(fx.ctx()).enabled);
}

/// Web test/test_device_auth_settings.py::test_a_save_in_another_process_is_seen_by_a_fresh_read_and_after_the_cache_time
#[tokio::test]
async fn a_write_elsewhere_is_seen_by_a_fresh_read() {
    let fx = Fx::off();
    assert!(!current(fx.ctx()).enabled);
    store::settings::write(
        &fx.conn(),
        &DeviceSettings {
            enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!current(fx.ctx()).enabled, "cached for 30 s");
    assert!(read(fx.ctx()).unwrap().enabled, "a fresh read sees it");
    assert!(current(fx.ctx()).enabled, "and replaces the cached copy");
}

/// Web test/test_device_auth_settings.py::test_store_writes_one_row_with_who_and_when
#[tokio::test]
async fn a_save_writes_one_row_with_who_and_when() {
    let fx = Fx::off();
    change(fx.ctx(), &json!({"enabled": true}), USER).unwrap();
    change(fx.ctx(), &json!({"write_enabled": false}), USER).unwrap();
    let s = store::settings::read(&fx.conn()).unwrap().unwrap();
    assert!(s.enabled);
    assert!(!s.write_enabled);
    assert_eq!(s.updated_by.as_deref(), Some(USER));
    assert_eq!(s.updated_at, Some(fx.now()));
    let rows: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_auth_settings", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(rows, 1);
}

/// Web test/test_device_auth_settings.py::test_what_cannot_be_stored_is_refused_naming_the_setting
/// (Desktop: the web's trusted proxies and client IP header are unknown
/// names here).
#[test]
fn what_cannot_be_stored_is_refused_naming_the_setting() {
    for (body, field, message) in [
        (
            json!({"enabled": "yes"}),
            "enabled",
            "Device sign-in must be true or false.",
        ),
        (
            json!({"write_enabled": 1}),
            "write_enabled",
            "Allow devices to trade must be true or false.",
        ),
        (
            json!({"trusted_proxies": "10.0.0.1"}),
            "trusted_proxies",
            "'trusted_proxies' is not a device sign-in setting.",
        ),
        (
            json!({"client_ip_header": "X-Real-IP"}),
            "client_ip_header",
            "'client_ip_header' is not a device sign-in setting.",
        ),
    ] {
        let e = validate(&body).unwrap_err();
        assert_eq!(e.field.as_deref(), Some(field));
        assert_eq!(e.message, message);
    }
}

/// Web test/test_device_auth_settings.py::test_a_body_that_is_not_an_object_is_refused
#[test]
fn a_body_that_is_not_an_object_is_refused() {
    for body in [json!([]), json!("on"), json!(null), json!(true)] {
        let e = validate(&body).unwrap_err();
        assert_eq!(e.field, None);
        assert_eq!(e.message, "The settings must be sent as a JSON object.");
    }
    assert_eq!(validate(&json!({})), Ok(Changes::default()));
}

/// Web test/test_device_auth_settings.py::test_turning_it_on_prepares_it_first_and_writes_the_audit_log
#[tokio::test]
async fn turning_it_on_prepares_it_first_and_writes_the_audit_log() {
    let fx = Fx::off();
    assert_eq!(signing_keys(fx.ctx()), 0, "nothing is made before it is on");
    let (before, after) = change(fx.ctx(), &json!({"enabled": true}), USER).unwrap();
    assert!(!before.enabled && after.enabled);
    assert_eq!(signing_keys(fx.ctx()), 1);
    assert_eq!(
        audit_events(fx.ctx(), "settings.changed"),
        vec![json!({"by": USER, "changes": {"enabled": [false, true]}})]
    );
}

/// Web test/test_device_auth_settings.py::test_turning_it_off_tells_the_live_feed_and_signs_nobody_out
#[tokio::test]
async fn turning_it_off_tells_the_live_feed_and_signs_nobody_out() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    change(fx.ctx(), &json!({"enabled": false}), USER).unwrap();
    assert!(rx.has_changed().unwrap());
    assert!(fx.grant(&d.device_id).revoked_at.is_none());
    assert_eq!(readiness(fx.ctx()), Readiness::TurnedOff);
}

/// Web test/test_device_auth_settings.py::test_every_change_is_audited_and_an_unchanged_save_writes_nothing
#[tokio::test]
async fn an_unchanged_save_writes_nothing() {
    let fx = Fx::new();
    let at = store::settings::read(&fx.conn())
        .unwrap()
        .unwrap()
        .updated_at;
    fx.advance(60);
    let (before, after) = change(fx.ctx(), &json!({"enabled": true}), "someone").unwrap();
    assert_eq!(before, after);
    let s = store::settings::read(&fx.conn()).unwrap().unwrap();
    assert_eq!(s.updated_at, at);
    assert_eq!(s.updated_by.as_deref(), Some(USER));
    assert_eq!(audit_events(fx.ctx(), "settings.changed").len(), 1);
}

/// Web test/test_device_auth_settings.py::test_a_failed_preparation_leaves_it_off
#[tokio::test]
async fn a_failed_preparation_leaves_it_off() {
    let fx = Fx::off();
    fx.conn()
        .execute_batch("ALTER TABLE device_signing_keys RENAME TO gone")
        .unwrap();
    assert!(matches!(
        change(fx.ctx(), &json!({"enabled": true}), USER),
        Err(ChangeError::NotPrepared)
    ));
    assert!(!current(fx.ctx()).enabled);
    assert!(audit_events(fx.ctx(), "settings.changed").is_empty());
}

/// Web test/test_device_auth_settings.py::test_saving_it_on_again_retries_a_preparation_that_failed
#[tokio::test]
async fn saving_it_on_again_retries_a_preparation_that_failed() {
    let fx = Fx::new();
    crate::device_auth::mark_not_prepared(fx.ctx(), &AppError::Internal("test".into()));
    assert_eq!(
        readiness(fx.ctx()),
        Readiness::NotReady(NotReady::NotPrepared)
    );
    let (before, after) = change(fx.ctx(), &json!({"enabled": true}), USER).unwrap();
    assert_eq!(before.enabled, after.enabled);
    assert_eq!(readiness(fx.ctx()), Readiness::On);
}

/// Turning "Allow devices to trade" off takes access away too: open
/// device sockets check their standing again.
#[tokio::test]
async fn turning_trading_off_announces() {
    let fx = Fx::new();
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    change(fx.ctx(), &json!({"write_enabled": false}), USER).unwrap();
    assert!(rx.has_changed().unwrap());
    rx.mark_unchanged();
    change(fx.ctx(), &json!({"write_enabled": true}), USER).unwrap();
    assert!(
        !rx.has_changed().unwrap(),
        "giving access back takes nothing away"
    );
}
