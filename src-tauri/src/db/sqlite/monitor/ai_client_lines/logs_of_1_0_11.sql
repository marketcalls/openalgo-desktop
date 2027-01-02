-- logs.db as versions 1.0.11 to 1.0.16 made it: what the schema texts of those tags
-- (db/sqlite/logs.rs, db/sqlite/monitor/mod.rs, mcp/store.rs,
-- agent/safety/audit/store.rs, device_auth) create, run in SQLite and read back from
-- sqlite_master. The same text in each of them.
CREATE TABLE migrations (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE order_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    api_type TEXT NOT NULL,
    request_data TEXT NOT NULL,
    response_data TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE INDEX idx_order_logs_created ON order_logs(created_at);
CREATE TABLE analyzer_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    api_type TEXT NOT NULL,
    request_data TEXT NOT NULL,
    response_data TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE INDEX idx_analyzer_logs_created ON analyzer_logs(created_at);
CREATE TABLE traffic_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    client_ip TEXT NOT NULL,
    method TEXT NOT NULL,
    path TEXT NOT NULL,
    status_code INTEGER NOT NULL,
    duration_ms REAL NOT NULL,
    host TEXT,
    error TEXT,
    user_id INTEGER
);
CREATE INDEX idx_traffic_logs_timestamp ON traffic_logs(timestamp);
CREATE INDEX idx_traffic_logs_path ON traffic_logs(path);
CREATE TABLE ip_bans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ip_address TEXT NOT NULL UNIQUE,
    ban_reason TEXT,
    ban_count INTEGER NOT NULL DEFAULT 1,
    banned_at TEXT NOT NULL,
    expires_at TEXT,
    is_permanent INTEGER NOT NULL DEFAULT 0,
    created_by TEXT NOT NULL DEFAULT 'system'
);
CREATE TABLE error_404_tracker (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ip_address TEXT NOT NULL UNIQUE,
    error_count INTEGER NOT NULL DEFAULT 1,
    first_error_at TEXT NOT NULL,
    last_error_at TEXT NOT NULL,
    paths_attempted TEXT
);
CREATE TABLE invalid_api_key_tracker (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ip_address TEXT NOT NULL UNIQUE,
    attempt_count INTEGER NOT NULL DEFAULT 1,
    first_attempt_at TEXT NOT NULL,
    last_attempt_at TEXT NOT NULL,
    api_keys_tried TEXT
);
CREATE TABLE login_attempts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL,
    ip_address TEXT,
    device_info TEXT,
    status TEXT NOT NULL,
    login_type TEXT,
    broker TEXT,
    failure_reason TEXT,
    timestamp TEXT NOT NULL
);
CREATE INDEX idx_login_attempts_timestamp ON login_attempts(timestamp);
CREATE TABLE error_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    level TEXT NOT NULL,
    logger TEXT,
    module TEXT,
    file TEXT,
    message TEXT NOT NULL,
    exception TEXT,
    request TEXT
);
CREATE INDEX idx_error_logs_ts ON error_logs(ts);
CREATE TABLE health_metrics (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    fd_count INTEGER,
    fd_limit INTEGER,
    fd_usage_percent REAL,
    fd_available INTEGER,
    fd_status TEXT,
    memory_rss_mb REAL,
    memory_vms_mb REAL,
    memory_percent REAL,
    memory_available_mb REAL,
    memory_swap_mb REAL,
    memory_status TEXT,
    db_connections_total INTEGER,
    db_connections TEXT,
    db_status TEXT,
    ws_connections_total INTEGER,
    ws_connections TEXT,
    ws_total_symbols INTEGER,
    ws_status TEXT,
    thread_count INTEGER,
    stuck_threads INTEGER,
    thread_details TEXT,
    thread_status TEXT,
    process_details TEXT,
    db_sizes TEXT,
    overall_status TEXT
);
CREATE INDEX idx_health_metrics_timestamp ON health_metrics(timestamp);
CREATE TABLE health_alerts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    alert_type TEXT,
    severity TEXT,
    metric_name TEXT,
    metric_value REAL,
    threshold_value REAL,
    message TEXT,
    acknowledged INTEGER NOT NULL DEFAULT 0,
    acknowledged_at TEXT,
    resolved INTEGER NOT NULL DEFAULT 0,
    resolved_at TEXT
);
CREATE TABLE order_latency (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    order_id TEXT NOT NULL,
    user_id INTEGER,
    broker TEXT,
    symbol TEXT,
    order_type TEXT,
    rtt_ms REAL,
    validation_latency_ms REAL,
    response_latency_ms REAL,
    overhead_ms REAL,
    total_latency_ms REAL NOT NULL,
    request_body TEXT,
    response_body TEXT,
    status TEXT,
    error TEXT
);
CREATE INDEX idx_order_latency_timestamp ON order_latency(timestamp);
CREATE INDEX idx_order_latency_broker ON order_latency(broker);
CREATE TABLE mcp_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts TEXT NOT NULL,
            jti TEXT,
            client_id TEXT NOT NULL DEFAULT '',
            tool TEXT NOT NULL DEFAULT '',
            scope TEXT NOT NULL DEFAULT '',
            params_hash TEXT NOT NULL DEFAULT '',
            duration_ms INTEGER NOT NULL DEFAULT 0,
            outcome TEXT NOT NULL,
            request_ip TEXT NOT NULL DEFAULT ''
        );
CREATE INDEX idx_mcp_audit_tool ON mcp_audit(tool);
CREATE TABLE device_auth_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts TEXT NOT NULL,
            event TEXT NOT NULL,
            ip TEXT,
            fields TEXT NOT NULL DEFAULT '{}'
        );
CREATE INDEX idx_device_auth_audit_event ON device_auth_audit(event);
CREATE TABLE ag_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts TEXT NOT NULL,
            phase TEXT NOT NULL,
            tool TEXT NOT NULL,
            conversation_id INTEGER,
            run_id TEXT,
            attempt_id INTEGER,
            args TEXT,
            risk_verdict TEXT,
            ok INTEGER,
            response TEXT,
            order_ids TEXT
        );
CREATE INDEX ix_ag_audit_conversation_ts ON ag_audit (conversation_id, ts);
CREATE INDEX ix_ag_audit_run_ts ON ag_audit (run_id, ts);
INSERT INTO migrations (name) VALUES ('001_import_main_analyzer_logs'), ('010_monitoring_tables'), ('011_import_main_monitoring'), ('011_redact_webhook_paths'), ('012_canonical_ban_addresses'), ('013_alert_severity_warn'), ('014_agent_audit');
