//! Every credential the desktop holds, read strictly (web
//! `test/test_chart_sync_credentials.py`). The web's `.env` and
//! environment cases have no desktop counterpart; the desktop adds its
//! extra stores, the coverage check against `drop_encrypted_values`, and
//! the locked case. Every value is assembled at run time, so no secret
//! scanner reads one as real.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::credentials::CredentialUpdate;
use crate::state::testing::{build, TestCtx};
use std::collections::{BTreeMap, BTreeSet};

fn ctx() -> TestCtx {
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-28T11:12:40Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    build(BrokerRegistry::default(), now)
}

/// A value of at least eight characters, distinct per name.
fn value(name: &str) -> String {
    ["fake", name, "0123456789"].concat()
}

fn found(held: &Held) -> BTreeMap<String, Kind> {
    held.pairs().map(|(k, v)| (v.to_string(), k)).collect()
}

/// The ChatGPT plan's tokens sit inside the saved sign-in; its scopes and
/// the account's email are not secrets.
#[tokio::test]
async fn a_chatgpt_sign_ins_tokens_are_found_inside_its_record() {
    use crate::agent::chatgpt::record::{save, Record, Tokens};
    let t = ctx();
    let record = Record {
        client_id: value("client"),
        subject: value("subject"),
        email: Some("trader@example.com".into()),
        host_id: value("host"),
        transferred: false,
        tokens: Some(Tokens {
            access: value("access").into(),
            refresh: value("refresh").into(),
            id: value("idtoken").into(),
            scopes: vec!["offline_access".into(), "chatgpt.tokens.use.direct".into()],
            expires_at: 1.0,
            earliest_refresh_at: None,
        }),
    };
    assert!(save(&t.ctx, &record));
    let found = found(&held(&t.ctx).unwrap());
    for token in ["access", "refresh", "idtoken"] {
        assert_eq!(
            found.get(&value(token)),
            Some(&Kind::ServerSecret),
            "{token}"
        );
    }
    for plain in [
        "trader@example.com",
        "offline_access",
        "chatgpt.tokens.use.direct",
    ] {
        assert!(!found.contains_key(plain), "{plain}");
    }
}

/// A connector's header value is searched for whole and without its scheme:
/// a trader pastes the key alone into an indicator.
#[tokio::test]
async fn a_connectors_key_is_found_with_and_without_its_scheme() {
    use crate::agent::mcp::headers::secret_name;
    let t = ctx();
    let (key, header) = (value("connector"), secret_name("acme", "Authorization"));
    let sent = format!("Bearer {}", key);
    let conn = t.ctx.sqlite.conn().unwrap();
    crate::agent::models::secrets::set(&conn, &t.ctx.security, &header, &sent).unwrap();
    drop(conn);
    let found = found(&held(&t.ctx).unwrap());
    assert_eq!(found.get(&key), Some(&Kind::ServerSecret));
    assert_eq!(found.get(&sent), Some(&Kind::ServerSecret));
}

/// One credential in every store the reader reads, each written with its
/// own store's sealing (so a reader that bound a value to another row
/// would fail here).
pub(crate) fn seed_every_store(ctx: &AppState) {
    let sec = &ctx.security;
    let conn = ctx.sqlite.conn().unwrap();
    crate::db::sqlite::api_keys::upsert_for_user(&conn, sec, "trader", &value("apikey")).unwrap();
    let update = CredentialUpdate {
        api_key: Some(value("brokerkey").as_str().into()),
        api_secret: Some(value("brokersecret").as_str().into()),
        api_key_market: Some(value("marketkey").as_str().into()),
        api_secret_market: Some(value("marketsecret").as_str().into()),
        client_id: None,
    };
    crate::db::sqlite::credentials::save(&conn, sec, "zerodha", update).unwrap();
    let (auth, nonce) = sec
        .encrypt(
            &value("authtoken"),
            &Aad::new("auth", "auth_token", "zerodha"),
        )
        .unwrap();
    let (feed, feed_nonce) = sec
        .encrypt(
            &value("feedtoken"),
            &Aad::new("auth", "feed_token", "zerodha"),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO auth (broker_id, auth_token_encrypted, auth_token_nonce, feed_token_encrypted, feed_token_nonce)
         VALUES ('zerodha', ?1, ?2, ?3, ?4)",
        rusqlite::params![auth, nonce, feed, feed_nonce],
    )
    .unwrap();
    let bot = crate::messaging::telegram::db::ConfigUpdate {
        token: Some(Some(value("bottoken"))),
        ..Default::default()
    };
    crate::messaging::telegram::db::update_bot_config(&conn, sec, bot, ctx.now()).unwrap();
    let link = crate::messaging::telegram::db::Link {
        telegram_id: 7,
        username: "trader",
        api_key: Some(&value("telegramcopy")),
        host_url: None,
        first_name: "T",
        last_name: "",
        telegram_username: "t",
        broker: "zerodha",
    };
    crate::messaging::telegram::db::create_or_update_user(&conn, sec, &link, ctx.now()).unwrap();
    let hook = ["https://hooks.slack.com/services/", &value("slack")].concat();
    crate::messaging::channels::store::save_webhook(
        &conn,
        sec,
        "slack",
        &hook,
        true,
        &[],
        ctx.now(),
    )
    .unwrap();
    crate::db::sqlite::user::insert(
        &conn,
        sec,
        "trader",
        "t@example.com",
        "h",
        &value("totpseed"),
    )
    .unwrap();
    let ngrok = crate::messaging::sealed::seal(
        sec,
        &crate::db::sqlite::tunnel::authtoken_aad(),
        &value("ngrok"),
    )
    .unwrap();
    let tunnel = crate::db::sqlite::tunnel::TunnelUpdate {
        enabled: None,
        authtoken: Some(Some(ngrok)),
        domain: None,
    };
    crate::db::sqlite::tunnel::save(&conn, &tunnel).unwrap();
    crate::agent::models::secrets::set(&conn, sec, "provider:openai", &value("openai")).unwrap();
    let (secret, secret_nonce) = sec
        .encrypt(
            &value("flowsecret"),
            &Aad::new("flow_workflows", "webhook_secret", "7"),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO flow_workflows (id, name, nodes, edges, webhook_token, webhook_secret,
             webhook_secret_nonce, webhook_enabled, created_at, updated_at)
         VALUES (7, 'Gap fade', '[]', '[]', ?1, ?2, ?3, 1, 't', 't')",
        rusqlite::params![value("flowtoken"), secret, secret_nonce],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO chartink_strategies (name, webhook_id) VALUES ('Scan', ?1)",
        [value("chartinkid")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO strategies (name, webhook_id, exchange, symbol) VALUES ('Old', ?1, 'NSE', 'SBIN')",
        [value("strategyid")],
    )
    .unwrap();
    drop(conn);
    seed_device_sign_in(ctx);
}

/// Device sign-in's rows: its signing key, a signed-in device (its grant
/// and refresh token) and a request still waiting for approval.
fn seed_device_sign_in(ctx: &AppState) {
    use crate::device_auth::{catalogue, network::Peer, service::start, Scope};
    crate::device_auth::testing::signed_in_device(ctx, &[Scope::ReadMarket]).unwrap();
    let peer = Peer::new(crate::server::source::Source::Local, false);
    let waiting = start::StartRequest {
        client_id: Some(catalogue::MOBILE.client_id),
        scope: None,
        device_name: Some("Waiting phone"),
        peer: &peer,
        host: "127.0.0.1:5000",
        user_agent: None,
    };
    start::start_authorization(ctx, &waiting).unwrap();
}

/// Web test_every_kind_is_found_from_its_table_or_the_environment
#[tokio::test]
async fn every_kind_is_found_from_its_store() {
    let t = ctx();
    seed_every_store(&t.ctx);

    let held = held(&t.ctx).unwrap();

    let want = [
        ("apikey", Kind::ApiKey),
        ("telegramcopy", Kind::ApiKey),
        ("brokerkey", Kind::BrokerKey),
        ("brokersecret", Kind::BrokerKey),
        ("marketkey", Kind::BrokerKey),
        ("marketsecret", Kind::BrokerKey),
        ("authtoken", Kind::BrokerToken),
        ("feedtoken", Kind::BrokerToken),
        ("bottoken", Kind::Telegram),
        ("totpseed", Kind::ServerSecret),
        ("ngrok", Kind::ServerSecret),
        ("openai", Kind::ServerSecret),
        ("flowtoken", Kind::ServerSecret),
        ("flowsecret", Kind::ServerSecret),
        ("chartinkid", Kind::ServerSecret),
        ("strategyid", Kind::ServerSecret),
    ];
    let found = found(&held);
    for (name, kind) in want {
        assert_eq!(found.get(&value(name)), Some(&kind), "{}", name);
    }
    let hook = ["https://hooks.slack.com/services/", &value("slack")].concat();
    assert_eq!(found.get(&hook), Some(&Kind::AlertChannel));
}

/// Web test_no_rows_and_no_environment_give_no_patterns_and_no_error
#[tokio::test]
async fn no_rows_give_no_patterns_and_no_error() {
    let t = ctx();
    let held = held(&t.ctx).unwrap();
    assert!(held.values().is_empty());
}

/// Web test_values_split_on_the_multi_part_separator_and_short_parts_are_dropped
#[tokio::test]
async fn values_split_on_the_multi_part_separator_and_short_parts_are_dropped() {
    let t = ctx();
    let conn = t.ctx.sqlite.conn().unwrap();
    let joined = [
        value("first"),
        ":::".into(),
        "short".into(),
        ":::".into(),
        value("second"),
    ]
    .concat();
    crate::db::sqlite::api_keys::upsert_for_user(&conn, &t.ctx.security, "trader", &joined)
        .unwrap();
    drop(conn);

    let held = held(&t.ctx).unwrap();

    let mut values = held.values();
    values.sort();
    assert_eq!(values, [value("first"), value("second")]);
}

/// Web test_values_saved_before_encryption_are_patterns_as_stored: a sealed
/// column holding text that is not sealed at all (saved before sealing)
/// is a pattern as stored.
#[tokio::test]
async fn values_saved_before_encryption_are_patterns_as_stored() {
    let t = ctx();
    let conn = t.ctx.sqlite.conn().unwrap();
    conn.execute("INSERT OR IGNORE INTO bot_config (id) VALUES (1)", [])
        .unwrap();
    conn.execute("UPDATE bot_config SET token = ?1", [value("plainbot")])
        .unwrap();
    drop(conn);

    let found = found(&held(&t.ctx).unwrap());

    assert_eq!(found.get(&value("plainbot")), Some(&Kind::Telegram));
}

/// Web test_a_stored_value_that_does_not_decrypt_raises: a ciphertext
/// moved to another row (its associated data names the first) does not
/// open, and that pauses chart sync instead of being read as "none".
#[tokio::test]
async fn a_stored_value_that_does_not_open_pauses() {
    let t = ctx();
    seed_every_store(&t.ctx);
    let conn = t.ctx.sqlite.conn().unwrap();
    conn.execute_batch(
        "INSERT INTO auth (broker_id, auth_token_encrypted, auth_token_nonce)
         SELECT 'upstox', auth_token_encrypted, auth_token_nonce FROM auth WHERE broker_id = 'zerodha'",
    )
    .unwrap();
    drop(conn);

    assert!(matches!(
        held(&t.ctx),
        Err(ChartSyncError::CheckUnavailable)
    ));
}

/// Web test_a_database_error_raises: a store that cannot be read pauses.
#[tokio::test]
async fn a_database_error_pauses() {
    let t = ctx();
    let conn = t.ctx.sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE chartink_strategies RENAME TO chartink_gone")
        .unwrap();
    drop(conn);

    assert!(matches!(
        held(&t.ctx),
        Err(ChartSyncError::CheckUnavailable)
    ));
}

/// Design review m9: while OpenAlgo is locked nothing opens, and that is
/// the locked answer, never the advice to generate the key again.
#[tokio::test]
async fn while_locked_the_answer_is_locked_not_paused() {
    let t = ctx();
    seed_every_store(&t.ctx);
    t.ctx.security.lock();

    assert!(matches!(held(&t.ctx), Err(ChartSyncError::Locked)));
}

/// Web test_nothing_it_builds_or_raises_shows_a_value
#[tokio::test]
async fn nothing_it_builds_shows_a_value() {
    let t = ctx();
    seed_every_store(&t.ctx);
    let held = held(&t.ctx).unwrap();

    let shown = format!("{:?}", held);

    assert!(
        shown.starts_with("Held(api_key=2, broker_key=4, broker_token=2"),
        "{}",
        shown
    );
    assert!(!shown.contains("fake"), "{}", shown);
    assert!(!format!("{:?}", ChartSyncError::CheckUnavailable).contains("fake"));
}

/// Web test_it_reads_afresh_each_time: a regenerated key counts at once.
#[tokio::test]
async fn it_reads_afresh_each_time() {
    let t = ctx();
    let conn = t.ctx.sqlite.conn().unwrap();
    crate::db::sqlite::api_keys::upsert_for_user(&conn, &t.ctx.security, "trader", &value("old"))
        .unwrap();
    assert_eq!(held(&t.ctx).unwrap().values(), [value("old")]);

    crate::db::sqlite::api_keys::upsert_for_user(&conn, &t.ctx.security, "trader", &value("new"))
        .unwrap();

    assert_eq!(held(&t.ctx).unwrap().values(), [value("new")]);
}

/// Every text cell of every table, by (table, column), with its row.
fn cells(conn: &rusqlite::Connection) -> BTreeMap<(String, String), BTreeSet<String>> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|t| t.unwrap())
        .collect();
    let mut out = BTreeMap::new();
    for table in tables {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM \"{}\"", table))
            .unwrap();
        let names: Vec<String> = stmt.column_names().map(|c| c.to_string()).collect();
        let mut rows = stmt.query([]).unwrap();
        let mut n = 0;
        while let Some(r) = rows.next().unwrap() {
            for (i, name) in names.iter().enumerate() {
                let cell = format!("{}:{:?}", n, r.get_ref(i).unwrap());
                out.entry((table.clone(), name.clone()))
                    .or_insert_with(BTreeSet::new)
                    .insert(cell);
            }
            n += 1;
        }
    }
    out
}

/// Columns `drop_encrypted_values` clears that hold no credential of
/// their own, each with why.
const NOT_CREDENTIALS: &[(&str, &str, &str)] = &[
    ("broker_credentials", "api_key_nonce", "a nonce"),
    ("broker_credentials", "api_secret_nonce", "a nonce"),
    ("broker_credentials", "api_key_market_nonce", "a nonce"),
    ("broker_credentials", "api_secret_market_nonce", "a nonce"),
    ("broker_credentials", "updated_at", "a time"),
    ("users", "totp_nonce", "a nonce"),
    ("users", "updated_at", "a time"),
    ("users", "totp_enabled", "a switch"),
    ("users", "totp_required_for_login", "a switch"),
    ("users", "totp_required_for_password_reset", "a switch"),
    ("users", "totp_required_for_mcp", "a switch"),
    ("bot_config", "is_active", "a switch"),
    ("flow_workflows", "webhook_secret_nonce", "a nonce"),
    ("flow_workflows", "webhook_enabled", "a switch"),
    ("flow_workflows", "updated_at", "a time"),
    ("alert_channels", "enabled", "a switch"),
    ("alert_channels", "updated_at", "a time"),
    ("ag_provider_model", "is_default", "a switch"),
    ("ag_provider_model", "last_test_ok", "a switch"),
    ("whatsapp_config", "is_paired", "a switch"),
    ("whatsapp_config", "is_active", "a switch"),
    // Device sign-in (`device_auth::store::drop_secrets`): its signing key
    // row goes, every device and its tokens are signed out, and every
    // request not collected is denied.
    ("device_signing_keys", "id", "a row id"),
    ("device_signing_keys", "kid", "the key's public id"),
    ("device_signing_keys", "algorithm", "the algorithm's name"),
    ("device_signing_keys", "private_key_nonce", "a nonce"),
    ("device_signing_keys", "created_at", "a time"),
    ("device_signing_keys", "is_active", "a switch"),
    ("device_grants", "revoked_at", "a time"),
    (
        "device_grants",
        "revoke_reason",
        "why a device was signed out",
    ),
    ("device_refresh_tokens", "revoked_at", "a time"),
    (
        "device_refresh_tokens",
        "revoke_reason",
        "why a token ended",
    ),
    ("device_authorizations", "status", "a request's state"),
    (
        "device_authorizations",
        "deny_reason",
        "why a request was denied",
    ),
    ("device_authorizations", "decided_at", "a time"),
];

/// What the reader leaves out on purpose, each with why.
const NOT_SEARCHED: &[(&str, &str, &str)] = &[
    (
        "whatsapp_users",
        "encrypted_api_key",
        "kept for the web's schema; the desktop never writes it",
    ),
    (
        "whatsapp_config",
        "session_blob",
        "a binary session snapshot, never text in a setup",
    ),
    (
        "device_signing_keys",
        "private_key_encrypted",
        "a random 32-byte signing seed made here, never shown to a trader or pasted into a setup",
    ),
];

/// What the reader searches, by the column `drop_encrypted_values` clears.
const SEARCHED: &[(&str, &str)] = &[
    ("broker_credentials", "api_key_encrypted"),
    ("broker_credentials", "api_secret_encrypted"),
    ("broker_credentials", "api_key_market_encrypted"),
    ("broker_credentials", "api_secret_market_encrypted"),
    ("auth", "*"),
    ("users", "totp_secret_encrypted"),
    ("bot_config", "token"),
    ("telegram_users", "encrypted_api_key"),
    ("settings", "ngrok_authtoken"),
    ("ag_secret", "*"),
    ("flow_workflows", "webhook_secret"),
    ("flow_workflows", "webhook_token"),
    ("alert_channels", "webhook_url"),
];

/// Design section 3.2: every column a fresh start clears (the encrypted
/// values, KEY-01) is searched by the reader or named here with why, so a
/// new encrypted column cannot be added without deciding.
#[tokio::test]
async fn the_reader_covers_every_column_a_fresh_start_clears() {
    let t = ctx();
    seed_every_store(&t.ctx);
    let conn = t.ctx.sqlite.conn().unwrap();
    conn.execute_batch(
        "INSERT INTO whatsapp_users (whatsapp_jid, phone_number, openalgo_username, encrypted_api_key)
         VALUES ('j', '91', 'trader', 'v1:n:c');
         INSERT OR REPLACE INTO whatsapp_config (id, session_blob, is_paired, is_active)
         VALUES (1, 'v1:n:c', 1, 1);
         INSERT INTO ag_provider_model (provider_kind, model_name, display_name, is_default,
             last_test_ok, created_at, updated_at)
         VALUES ('openai', 'gpt-4o', 'GPT-4o', 1, 1, 't', 't');",
    )
    .unwrap();
    let before = cells(&conn);
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    crate::db::sqlite::key_vault::drop_encrypted_values(&conn).unwrap();
    conn.execute_batch("COMMIT").unwrap();
    let after = cells(&conn);

    let mut undecided = Vec::new();
    for (place, cells) in &before {
        if after.get(place) == Some(cells) {
            continue;
        }
        let (table, column) = (place.0.as_str(), place.1.as_str());
        let named =
            |list: &[(&str, &str, &str)]| list.iter().any(|(t, c, _)| (*t, *c) == (table, column));
        let searched = SEARCHED
            .iter()
            .any(|(t, c)| *t == table && (*c == column || *c == "*"));
        if !searched && !named(NOT_CREDENTIALS) && !named(NOT_SEARCHED) {
            undecided.push(format!("{}.{}", table, column));
        }
    }
    assert!(
        undecided.is_empty(),
        "a fresh start clears columns chart sync neither searches nor names: {:?}",
        undecided
    );
}
