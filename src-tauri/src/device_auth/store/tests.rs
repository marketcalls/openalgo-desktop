use super::*;
use crate::device_auth::tests::{local, Fx};
use rusqlite::params;

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn tables(conn: &Connection) -> Vec<String> {
    let mut st = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'device_%'
              ORDER BY name",
        )
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap()
}

/// Web test/test_device_auth_db.py::test_init_db_creates_the_four_tables
/// (Desktop: five, the settings table among them; the audit table is in
/// `logs.db`).
#[tokio::test]
async fn the_migration_creates_the_five_tables_and_the_audit_table() {
    let fx = Fx::off();
    assert_eq!(
        tables(&fx.conn()),
        [
            "device_auth_settings",
            "device_authorizations",
            "device_grants",
            "device_refresh_tokens",
            "device_signing_keys"
        ]
    );
    let logs = fx.ctx().logs.conn().unwrap();
    assert_eq!(tables(&logs), ["device_auth_audit"]);
}

/// Web test/test_device_auth_db.py::test_partial_unique_index_on_pending_user_codes
#[tokio::test]
async fn one_pending_request_per_user_code() {
    let fx = Fx::off();
    let c = fx.conn();
    let insert = |device: &str, status: &str| {
        c.execute(
            "INSERT INTO device_authorizations (device_code_digest, user_code_digest, client_id,
                 device_name, requested_scopes, status, created_at, expires_at)
             VALUES (?1, 'U', 'openalgo-mobile', 'P', 'read:market', ?2, 0, 600)",
            params![device, status],
        )
    };
    insert("d1", "pending").unwrap();
    assert!(insert("d2", "pending").is_err(), "a second pending code");
    insert("d3", "denied").unwrap();
    insert("d4", "consumed").unwrap();
    assert!(
        insert("d1", "denied").is_err(),
        "device code digests are unique"
    );
}

/// Web test/test_device_auth_db.py::test_claim_wins_once and
/// test_claim_where_none_means_is_null
#[tokio::test]
async fn a_claim_wins_once_and_none_means_is_null() {
    let fx = Fx::off();
    let c = fx.conn();
    c.execute(
        "INSERT INTO device_authorizations (device_code_digest, user_code_digest, client_id,
             device_name, requested_scopes, created_at, expires_at)
         VALUES ('d', 'u', 'openalgo-mobile', 'P', 'read:market', 0, 600)",
        [],
    )
    .unwrap();
    let id = c.last_insert_rowid();
    let claim_it = |status: &str| {
        claim(
            &c,
            requests::TABLE,
            id,
            &[("status", Some(&requests::PENDING)), ("decided_at", None)],
            &[("status", &status), ("decided_at", &1_i64)],
        )
        .unwrap()
    };
    assert!(claim_it(requests::APPROVED));
    assert!(!claim_it(requests::DENIED), "the second caller loses");
    assert_eq!(
        requests::by_id(&c, id).unwrap().unwrap().status,
        requests::APPROVED
    );
}

/// Web test/test_migrate_device_auth.py::test_creates_the_tables_and_keeps_every_other_row,
/// test_a_second_run_changes_nothing and
/// test_a_migrated_database_has_device_sign_in_off_with_trading_allowed,
/// on a populated database forced back to the schema before 103.
#[tokio::test]
async fn the_migration_on_a_populated_database_forced_back() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let c = fx.conn();
    let users = count(&c, "SELECT COUNT(*) FROM users");
    let keys = count(&c, "SELECT COUNT(*) FROM api_keys");
    c.execute_batch(
        "DROP TABLE device_refresh_tokens; DROP TABLE device_authorizations;
         DROP TABLE device_grants; DROP TABLE device_signing_keys;
         DROP TABLE device_auth_settings;
         DELETE FROM migrations WHERE name = '103_device_auth';",
    )
    .unwrap();
    crate::db::sqlite::migrations::run_migrations(&c).unwrap();
    assert_eq!(tables(&c).len(), 5);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM users"), users);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM api_keys"), keys);
    assert_eq!(
        count(&c, "SELECT COUNT(*) FROM device_auth_settings"),
        0,
        "off"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM migrations WHERE name = '103_device_auth'"
        ),
        1
    );
    // A second run changes nothing, and a run of the step itself keeps rows.
    settings::write(
        &c,
        &crate::device_auth::settings::DeviceSettings {
            enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    crate::db::sqlite::migrations::run_migrations(&c).unwrap();
    migrate(&c).unwrap();
    assert!(
        settings::read(&c).unwrap().unwrap().enabled,
        "a saved setting survives"
    );
    assert!(grants::by_public_id(&c, &d.device_id).unwrap().is_none());
}

fn populated() -> (Fx, String, String) {
    let fx = Fx::new();
    let a = fx.device(&["read:market"]);
    let b = fx.device(&["read:market", "write:orders"]);
    fx.refresh(&a.refresh_token, None).unwrap();
    fx.start(&local(), Some("read:market"));
    (fx, a.device_id, b.device_id)
}

/// Design revision R4 M3: a fresh start signs every device out, denies
/// every request not collected, and deletes the signing keys (the one
/// encrypted column), inside the vault's transaction.
#[tokio::test]
async fn drop_secrets_signs_everyone_out_and_deletes_the_keys() {
    let (fx, a, b) = populated();
    let c = fx.conn();
    drop_secrets(&c).unwrap();
    for id in [&a, &b] {
        let g = fx.grant(id);
        assert!(g.revoked_at.is_some());
        assert_eq!(g.revoke_reason.as_deref(), Some("password_changed"));
        assert_eq!(refresh_tokens::live_count(&c, g.id).unwrap(), 0);
    }
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM device_authorizations WHERE status IN ('pending','approved')"
        ),
        0
    );
    assert_eq!(count(&c, "SELECT COUNT(*) FROM device_signing_keys"), 0);
}

/// An account reset deletes every row of the five tables, in foreign-key
/// order (foreign keys are on), and the switch goes back to off.
#[tokio::test]
async fn wipe_deletes_every_row_in_foreign_key_order() {
    let (fx, _, _) = populated();
    let c = fx.conn();
    assert!(
        count(
            &c,
            "SELECT COUNT(*) FROM device_refresh_tokens WHERE parent_id IS NOT NULL"
        ) > 0
    );
    wipe(&c).unwrap();
    for t in tables(&c) {
        assert_eq!(
            count(&c, &format!("SELECT COUNT(*) FROM {}", t)),
            0,
            "{}",
            t
        );
    }
}

/// Web test/test_device_auth_grants.py::test_purge_expired_removes_exactly_what_the_rules_name,
/// on a populated database with a rotated chain (design revision M9: the
/// foreign keys are on, so the order matters).
#[tokio::test]
async fn purge_removes_exactly_what_the_rules_name() {
    let (fx, a, b) = populated();
    let c = fx.conn();
    let now = fx.now();
    // `a` signed out 31 days ago; `b` live. The rotated token of `a` is
    // gone with it; an old request goes; a fresh one stays.
    c.execute(
        "UPDATE device_grants SET revoked_at = ?1, revoke_reason = 'signed_out'
          WHERE public_id = ?2",
        params![now - 31 * 86_400, a],
    )
    .unwrap();
    c.execute(
        "UPDATE device_authorizations SET created_at = ?1 WHERE status = 'consumed'",
        params![now - 2 * 86_400],
    )
    .unwrap();
    let ga = fx.grant(&a).id;
    let purged = purge_expired(&c, now - 86_400, now - 30 * 86_400, now - 31 * 86_400).unwrap();
    assert_eq!(purged.grants, 1);
    assert_eq!(purged.tokens, 2, "a's first token and its successor");
    assert_eq!(purged.requests, 2, "the two consumed requests");
    assert!(grants::by_public_id(&c, &a).unwrap().is_none());
    assert!(grants::by_public_id(&c, &b).unwrap().is_some());
    assert_eq!(
        count(
            &c,
            &format!(
                "SELECT COUNT(*) FROM device_refresh_tokens WHERE grant_id = {}",
                ga
            )
        ),
        0
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM device_authorizations WHERE status = 'pending'"
        ),
        1
    );
}

/// Web test/test_device_auth_grants.py::test_purge_removes_a_grant_lapsed_more_than_30_days_ago,
/// and a rotated token older than 31 days goes while its live successor
/// stays.
#[tokio::test]
async fn purge_removes_a_long_lapsed_device_and_old_rotated_tokens() {
    let (fx, a, b) = populated();
    let c = fx.conn();
    let now = fx.now();
    c.execute(
        "UPDATE device_grants SET expires_at = ?1 WHERE public_id = ?2",
        params![now - 31 * 86_400, b],
    )
    .unwrap();
    c.execute(
        "UPDATE device_refresh_tokens SET revoked_at = ?1 WHERE revoke_reason = 'rotated'",
        params![now - 32 * 86_400],
    )
    .unwrap();
    let purged = purge_expired(&c, now - 86_400, now - 30 * 86_400, now - 31 * 86_400).unwrap();
    assert_eq!(purged.grants, 1);
    assert!(grants::by_public_id(&c, &b).unwrap().is_none());
    let ga = fx.grant(&a).id;
    assert_eq!(
        count(
            &c,
            &format!(
                "SELECT COUNT(*) FROM device_refresh_tokens WHERE grant_id = {}",
                ga
            )
        ),
        1,
        "the rotated token went, its successor stays"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM device_refresh_tokens WHERE parent_id IS NOT NULL"
        ),
        0
    );
}
