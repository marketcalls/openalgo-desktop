use super::*;
use crate::device_auth::tests::Fx;
use serde_json::json;

fn rows(ctx: &AppState) -> Vec<(String, String, Option<String>, Value)> {
    let c = ctx.logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT ts, event, ip, fields FROM device_auth_audit ORDER BY id")
        .unwrap();
    st.query_map([], |r| {
        let fields: String = r.get(3)?;
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            serde_json::from_str(&fields).unwrap(),
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<Vec<_>>>()
    .unwrap()
}

/// Web test/test_device_auth_audit.py::test_audit_writes_event_ts_and_ip
#[tokio::test]
async fn audit_writes_event_ts_ip_and_fields() {
    let fx = Fx::off();
    audit(
        fx.ctx(),
        "request.created",
        Some("192.168.1.23"),
        fields([("request_id", json!(7))]),
    );
    let got = rows(fx.ctx());
    assert_eq!(got.len(), 1);
    let (ts, event, ip, f) = &got[0];
    assert!(!ts.is_empty());
    assert_eq!(event, "request.created");
    assert_eq!(ip.as_deref(), Some("192.168.1.23"));
    assert_eq!(f, &json!({"request_id": 7}));
}

/// Web test/test_device_auth_audit.py::test_forbidden_keys_never_reach_the_file
#[tokio::test]
async fn forbidden_keys_never_reach_the_table() {
    let fx = Fx::off();
    let mut f = Map::new();
    for k in FORBIDDEN_KEYS {
        f.insert(k.to_string(), json!("secret-value"));
    }
    f.insert("device_id".into(), json!("d1"));
    warn(fx.ctx(), "device.signed_out", None, f);
    let got = rows(fx.ctx());
    assert_eq!(got[0].3, json!({"device_id": "d1"}));
    let c = fx.ctx().logs.conn().unwrap();
    let all: String = c
        .query_row(
            "SELECT group_concat(fields) FROM device_auth_audit",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!all.contains("secret-value"));
}

/// Web test/test_device_auth_audit.py::test_forbidden_keys_cover_the_design_list
#[test]
fn forbidden_keys_cover_the_design_list() {
    for k in [
        "access_token",
        "refresh_token",
        "device_code",
        "user_code",
        "typed_code",
        "password",
        "totp_code",
        "apikey",
        "api_key",
        "token",
        "body",
        "request_body",
    ] {
        assert!(FORBIDDEN_KEYS.contains(&k), "{}", k);
    }
}

/// Web test/test_device_auth_audit.py::test_audit_never_raises
#[tokio::test]
async fn audit_never_fails_its_caller() {
    let fx = Fx::off();
    fx.ctx()
        .logs
        .conn()
        .unwrap()
        .execute_batch("DROP TABLE device_auth_audit")
        .unwrap();
    audit(fx.ctx(), "request.created", None, Map::new());
    warn(fx.ctx(), "device.signed_out", None, Map::new());
}

/// Web test/test_device_auth_audit.py::test_a_file_past_the_threshold_is_cut_to_max_lines,
/// as a table: the newest 5,000 entries are kept.
#[tokio::test]
async fn the_table_keeps_the_newest_entries() {
    let fx = Fx::off();
    let c = fx.ctx().logs.conn().unwrap();
    for i in 0..(super::super::store::audit::MAX_ROWS + 25) {
        super::super::store::audit::insert(&c, "t", "e", None, &format!("{{\"n\":{}}}", i))
            .unwrap();
    }
    let (count, oldest): (i64, String) = c
        .query_row(
            "SELECT COUNT(*), (SELECT fields FROM device_auth_audit ORDER BY id LIMIT 1)
               FROM device_auth_audit",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(count, super::super::store::audit::MAX_ROWS);
    assert_eq!(oldest, "{\"n\":25}");
}
