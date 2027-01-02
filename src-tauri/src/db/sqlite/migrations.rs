//! SQLite database migrations

use crate::error::Result;
use rusqlite::Connection;

mod legacy;
pub use legacy::run_legacy_schema;

/// One migration's work on the connection it is given.
type Step = fn(&Connection) -> Result<()>;

/// The migrations after the legacy schema, in order: a name recorded in the
/// `migrations` table once its step has run in one transaction. A new
/// migration is one more row; never rename one that has shipped.
const RUST_MIGRATIONS: &[(&str, Step)] = &[
    ("037_users_email_totp", m037_users_email_totp),
    ("038_auth_session_columns", m038_auth_session_columns),
    ("039_api_keys_lookup", m039_api_keys_lookup),
    ("040_pending_oauth", m040_pending_oauth),
    ("041_server_settings", m041_server_settings),
    (
        "042_broker_credentials_market",
        m042_broker_credentials_market,
    ),
    ("043_symtoken_master", super::symbol::migrate_symtoken),
    ("050_market_calendar", super::market_calendar::migrate),
    (
        "051_security_settings",
        super::webui::migrate_security_settings,
    ),
    ("052_leverage_config", super::webui::migrate_leverage),
    (
        "060_action_center_pending_orders",
        super::action_center::migrate,
    ),
    ("061_watchlists", super::watchlist::migrate),
    ("062_alert_log", super::alert_log::migrate),
    ("063_strategy_portfolio", super::strategy_portfolio::migrate),
    ("064_pending_oauth_redirect", m064_pending_oauth_redirect),
    (
        "065_symtoken_contract_value",
        super::symbol::migrate_contract_value,
    ),
    (
        "066_master_contract_status",
        super::master_contract_status::migrate,
    ),
    ("070_telegram", crate::messaging::telegram::db::migrate),
    ("071_whatsapp", crate::messaging::whatsapp::db::migrate),
    ("072_strategy_module", crate::strategy::store::migrate),
    ("073_strategy_book", crate::strategy::book::migrate),
    (
        "074_openscript_runner",
        crate::trading::runner::store::migrate,
    ),
    ("075_scalping", crate::scalping::store::migrate),
    ("076_chartink", crate::chartink::store::migrate),
    ("077_mcp", crate::mcp::store::migrate),
    (
        "078_scalping_exit_attempts",
        crate::scalping::store::migrate_exit_attempts,
    ),
    ("080_broker_redirect_url", m080_broker_redirect_url),
    ("081_broker_rate_plan", super::rate_plan::migrate),
    ("082_key_vault", super::key_vault::migrate),
    ("083_symtoken_owner", super::symbol::migrate_owner),
    (
        "084_openscript_unconfirmed",
        crate::trading::runner::store::migrate_unconfirmed,
    ),
    (
        "085_scalping_unconfirmed",
        crate::scalping::unconfirmed::migrate,
    ),
    (
        "086_strategy_revision",
        crate::strategy::store::migrate_revision,
    ),
    ("087_chart_prefs", super::chart_prefs::migrate),
    (
        "088_openscript_pending_link",
        crate::trading::runner::store::migrate_pending_link,
    ),
    (
        "089_pending_orders_force_live",
        super::action_center::migrate_force_live,
    ),
    (
        "090_strategy_run_account",
        crate::strategy::store::migrate_run_account,
    ),
    (
        "091_scalping_stop_owner",
        crate::scalping::store::migrate_stop_owner,
    ),
    (
        "092_pending_orders_owner",
        super::action_center::migrate_owner,
    ),
    ("093_broker_daily_requests", super::request_count::migrate),
    (
        "094_openscript_identity",
        crate::trading::runner::store::migrate_identity,
    ),
    (
        "095_whatsapp_command_logs_executed_at",
        crate::messaging::whatsapp::db::migrate_executed_at,
    ),
    ("096_ngrok_tunnel", super::tunnel::migrate),
    (
        "097_agent_core",
        crate::agent::conversations::store::migrate,
    ),
    ("098_agent_config", crate::agent::models::migration::migrate),
    ("099_agent_safety", crate::agent::safety::migrate),
    ("100_flow_core", crate::flow::store::migrate),
    (
        "101_muhurat_2026",
        super::market_calendar::migrate_muhurat_2026,
    ),
    (
        "102_alert_channels",
        crate::messaging::channels::store::migrate,
    ),
    ("103_device_auth", crate::device_auth::store::migrate),
    ("104_chart_sync", crate::trading::chart_sync::store::migrate),
    (
        "105_fo_close_dec_2026",
        super::market_calendar::migrate_fo_close_dec_2026,
    ),
    (
        "106_mcp_remote_orders",
        crate::mcp::store::migrate_remote_orders,
    ),
    ("107_sign_in_proofs", super::sign_in_proofs::migrate),
    ("108_broker_order_markets", super::order_markets::migrate),
    (
        "109_pending_orders_client_tag",
        super::action_center::migrate_client_tag,
    ),
    (
        "110_market_holidays_2027",
        super::market_calendar::add_holidays_2027,
    ),
    (
        "111_strategy_book_modes",
        crate::strategy::book::migrate_modes,
    ),
    (
        "112_forget_cut_bse_names",
        super::symbol::forget_cut_bse_names,
    ),
    (
        "116_firstock_types_are_eq",
        super::symbol::correct_firstock_types,
    ),
    (
        "117_agent_chat_identity",
        crate::agent::conversations::store::migrate_identity,
    ),
    ("118_agent_usage", crate::agent::usage::ledger::migrate),
    (
        "122_chatgpt_plan_sign_in",
        crate::agent::chatgpt::record::migrate,
    ),
    (
        "123_agent_mcp_connectors",
        crate::agent::mcp::store::migrate,
    ),
    (
        "124_agent_key_servers",
        crate::agent::models::key_server::migrate,
    ),
    ("127_agent_bots", crate::agent::bots::store::migrate),
    (
        "128_agent_bot_memory",
        crate::agent::bots::memory::store::migrate,
    ),
    (
        "129_agent_bot_skills",
        crate::agent::bots::learned_skills::store::migrate,
    ),
    (
        "130_agent_uploaded_skills",
        crate::agent::skills::store::migrate,
    ),
    (
        "131_agent_noticed_through",
        crate::agent::bots::notice::store::migrate,
    ),
    (
        "132_agent_approval_level",
        crate::agent::bots::levels::store::migrate,
    ),
    (
        "133_agent_chat_read_outside",
        crate::agent::bots::lasting::migrate,
    ),
    (
        "135_agent_mcp_permissions",
        crate::agent::mcp::store::migrate_permissions,
    ),
    ("136_agent_media", crate::agent::media::store::migrate),
    (
        "144_agent_follow_ups",
        crate::agent::follow_ups::store::migrate,
    ),
    (
        "150_agent_unattended",
        crate::agent::unattended::store::migrate,
    ),
    ("151_agent_inbox", crate::agent::inbox::store::migrate),
    (
        "152_agent_check_backs",
        crate::agent::check_backs::store::migrate,
    ),
    ("153_agent_watches", crate::agent::watches::store::migrate),
    ("157_agent_transfer", crate::agent::transfer::store::migrate),
    ("160_agent_routines", crate::agent::routines::store::migrate),
    (
        "161_agent_routine_reports",
        crate::agent::routines::store::reports::migrate,
    ),
    (
        "162_agent_routine_calls",
        crate::agent::routines::store::calls::migrate,
    ),
    (
        "163_agent_routine_address",
        crate::agent::routines::store::address::migrate,
    ),
    (
        "164_agent_routine_page",
        crate::agent::routines::store::pages::migrate,
    ),
    (
        "168_agent_chat_apps",
        crate::agent::chat_apps::store::migrate,
    ),
    (
        "176_agent_mcp_show_views",
        crate::agent::mcp::store::views::migrate,
    ),
    ("177_agent_apps", crate::agent::apps::store::migrate),
    (
        "179_agent_chat_opened_on",
        crate::agent::conversations::store::beside_chart::migrate,
    ),
    (
        "180_agent_bot_setup",
        crate::agent::bots::setup::store::migrate,
    ),
    (
        "181_agent_routine_run_orders",
        crate::agent::routines::store::orders::migrate,
    ),
    (
        "183_agent_routine_script",
        crate::agent::routines::store::scripts::migrate,
    ),
];

/// Run all database migrations
pub fn run_migrations(conn: &Connection) -> Result<()> {
    // Create migrations table
    conn.execute(
        "CREATE TABLE IF NOT EXISTS migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
        [],
    )?;

    run_legacy_schema(conn)?;
    for (name, step) in RUST_MIGRATIONS {
        run_rust_migration(conn, name, *step)?;
    }

    tracing::info!("Database migrations completed");
    Ok(())
}

/// Whether a migration has been recorded.
pub fn is_applied(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE name = ?)",
        [name],
        |row| row.get(0),
    )?)
}

/// Record a migration as applied (used by data migrations run from Rust).
pub fn mark_applied(conn: &Connection, name: &str) -> Result<()> {
    conn.execute("INSERT OR IGNORE INTO migrations (name) VALUES (?)", [name])?;
    Ok(())
}

/// Run a migration written in Rust, inside one transaction, once.
fn run_rust_migration(conn: &Connection, name: &str, f: Step) -> Result<()> {
    if is_applied(conn, name)? {
        return Ok(());
    }
    tracing::info!("Running migration: {}", name);
    conn.execute_batch("BEGIN IMMEDIATE")?;
    match f(conn).and_then(|_| mark_applied(conn, name)) {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

pub fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(names.iter().any(|n| n == column))
}

/// `ALTER TABLE ADD COLUMN` only when the column is missing, so a migration
/// re-run on a partially migrated database never fails.
pub(crate) fn add_column(conn: &Connection, table: &str, column: &str, decl: &str) -> Result<()> {
    if !column_exists(conn, table, column)? {
        conn.execute_batch(&format!(
            "ALTER TABLE {} ADD COLUMN {} {}",
            table, column, decl
        ))?;
    }
    Ok(())
}

fn m037_users_email_totp(conn: &Connection) -> Result<()> {
    add_column(conn, "users", "email", "TEXT")?;
    add_column(conn, "users", "totp_secret_encrypted", "TEXT")?;
    add_column(conn, "users", "totp_nonce", "TEXT")?;
    add_column(conn, "users", "totp_enabled", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(
        conn,
        "users",
        "totp_required_for_login",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "users",
        "totp_required_for_password_reset",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "users",
        "totp_required_for_mcp",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    Ok(())
}

fn m038_auth_session_columns(conn: &Connection) -> Result<()> {
    add_column(conn, "auth", "user_id", "TEXT")?;
    add_column(conn, "auth", "user_name", "TEXT")?;
    add_column(conn, "auth", "authenticated_at", "TEXT")?;
    add_column(conn, "auth", "is_revoked", "INTEGER NOT NULL DEFAULT 0")?;
    // Backfill from the row's own history rather than "now": a token issued
    // before the last 03:00 IST boundary must stay expired after the upgrade.
    conn.execute_batch(
        "UPDATE auth SET authenticated_at = COALESCE(authenticated_at,
            strftime('%Y-%m-%dT%H:%M:%SZ', updated_at),
            strftime('%Y-%m-%dT%H:%M:%SZ', created_at))",
    )?;
    Ok(())
}

fn m039_api_keys_lookup(conn: &Connection) -> Result<()> {
    add_column(conn, "api_keys", "lookup_hmac", "TEXT")?;
    add_column(
        conn,
        "api_keys",
        "order_mode",
        "TEXT NOT NULL DEFAULT 'auto'",
    )?;
    conn.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_api_keys_lookup ON api_keys(lookup_hmac)
         WHERE lookup_hmac IS NOT NULL",
    )?;
    Ok(())
}

fn m040_pending_oauth(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS pending_oauth (
            state_hash TEXT PRIMARY KEY,
            broker TEXT NOT NULL,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// The callback address a pending sign-in's authorize URL was built with,
/// for the code exchange (Upstox checks it byte for byte), and the hash of
/// the browser session that started it, for redirects that drop `state`.
/// the hash of a broker-issued login id the callback may repeat (Dhan's
/// `consentAppId`). Rows from before the columns have none: they fall back
/// to the web redirect convention and can only be completed with `state`.
fn m064_pending_oauth_redirect(conn: &Connection) -> Result<()> {
    add_column(conn, "pending_oauth", "redirect_uri", "TEXT")?;
    add_column(conn, "pending_oauth", "session_hash", "TEXT")?;
    add_column(conn, "pending_oauth", "binding_hash", "TEXT")?;
    Ok(())
}

fn m041_server_settings(conn: &Connection) -> Result<()> {
    add_column(conn, "settings", "http_port", "INTEGER")?;
    add_column(conn, "settings", "ws_port", "INTEGER")?;
    add_column(conn, "settings", "bind_host", "TEXT")?;
    add_column(conn, "settings", "active_broker", "TEXT")?;
    add_column(conn, "settings", "redirect_url", "TEXT")?;
    add_column(conn, "settings", "host_server", "TEXT")?;
    add_column(conn, "settings", "websocket_url", "TEXT")?;
    add_column(
        conn,
        "settings",
        "ngrok_allow",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    // Backfill from what the user already chose for the old webhook server;
    // only fill what is still empty.
    conn.execute_batch(
        "UPDATE settings SET
            http_port = COALESCE(http_port, webhook_port, 5000),
            ws_port = COALESCE(ws_port, 8765),
            bind_host = COALESCE(bind_host, webhook_host, '127.0.0.1'),
            host_server = COALESCE(host_server, ngrok_url),
            active_broker = COALESCE(active_broker, default_broker)
         WHERE id = 1",
    )?;
    Ok(())
}

fn m042_broker_credentials_market(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "broker_credentials",
        "api_key_market_encrypted",
        "TEXT",
    )?;
    add_column(conn, "broker_credentials", "api_key_market_nonce", "TEXT")?;
    add_column(
        conn,
        "broker_credentials",
        "api_secret_market_encrypted",
        "TEXT",
    )?;
    add_column(
        conn,
        "broker_credentials",
        "api_secret_market_nonce",
        "TEXT",
    )?;
    Ok(())
}

/// The redirect URL kept with each broker's keys (one key set per broker,
/// for as many brokers as the trader likes). Empty means the automatic URL.
/// No backfill: the single `settings.redirect_url` stays the fallback for
/// the broker it names (`BrokerConfigService::redirect_url`), so the address
/// a sign-in uses is the same after the upgrade as before it.
fn m080_broker_redirect_url(conn: &Connection) -> Result<()> {
    add_column(conn, "broker_credentials", "redirect_url", "TEXT")
}
