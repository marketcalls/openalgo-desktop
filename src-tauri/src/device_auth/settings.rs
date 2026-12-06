//! Device sign-in's settings, what the admin sets on Admin, Device sign-in
//! (web `utils/device_auth/settings.py`).
//!
//! Two switches, stored in the one-row `device_auth_settings` table and
//! never anywhere else:
//!
//! - `enabled`, off until the admin turns it on, on a new install and after
//!   the upgrade alike. Off stops new sign-ins and makes the API and the
//!   feed refuse device tokens; nobody is signed out, so the devices work
//!   again when it is turned back on.
//! - `write_enabled`, "Allow devices to trade", on. Off makes Trading not
//!   grantable and refused.
//!
//! The web's other two (trusted proxies, client IP header) do not exist on
//! Desktop, which reads no forwarding header; naming them is refused like
//! any unknown setting.
//!
//! **Read when used, no restart**: [`current`] keeps the row 30 s; a save
//! invalidates after its commit. **Fail closed**: no row means the
//! defaults (off); a table that cannot be read answers the defaults too,
//! uncached, logged at most once a minute. The table is plain, so it is
//! readable while OpenAlgo is locked.

use super::store;
use crate::error::AppError;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

/// The stored settings, or the defaults when nothing is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSettings {
    pub enabled: bool,
    pub write_enabled: bool,
    /// When the admin last saved (epoch seconds), and who.
    pub updated_at: Option<i64>,
    pub updated_by: Option<String>,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        DeviceSettings {
            enabled: false,
            write_enabled: true,
            updated_at: None,
            updated_by: None,
        }
    }
}

/// The settings' names, in the order the admin page shows them.
pub const FIELDS: [&str; 2] = ["enabled", "write_enabled"];

fn label(name: &str) -> &'static str {
    if name == "enabled" {
        "Device sign-in"
    } else {
        "Allow devices to trade"
    }
}

/// How often an unreadable table is logged.
const UNREADABLE_LOG_EVERY: Duration = Duration::from_secs(60);

fn load(ctx: &AppState) -> crate::error::Result<DeviceSettings> {
    let conn = ctx.sqlite.conn()?;
    Ok(store::settings::read(&conn)?.unwrap_or_default())
}

fn log_unreadable(ctx: &AppState, e: &AppError) {
    let mut last = ctx.device_auth.settings_unreadable_logged.lock();
    if last.is_some_and(|t| t.elapsed() < UNREADABLE_LOG_EVERY) {
        return;
    }
    *last = Some(Instant::now());
    tracing::error!(
        "Device sign-in: its settings could not be read, so it is treated as off: {}",
        e
    );
}

/// The settings in force now (cached 30 s); the defaults, device sign-in
/// off, when nothing is stored or the table cannot be read.
pub fn current(ctx: &AppState) -> DeviceSettings {
    let cache = &ctx.device_auth.settings;
    let now = Instant::now();
    let (hit, generation) = cache.get_with_generation(&(), now);
    if let Some(v) = hit {
        return v;
    }
    match load(ctx) {
        Ok(v) => {
            cache.fill((), v.clone(), generation, now);
            v
        }
        Err(e) => {
            log_unreadable(ctx, &e);
            DeviceSettings::default()
        }
    }
}

/// The settings read now, replacing the cached copy (the feed reads them
/// afresh when a device authenticates); `None` when unreadable.
pub fn read(ctx: &AppState) -> Option<DeviceSettings> {
    let cache = &ctx.device_auth.settings;
    let generation = cache.generation();
    match load(ctx) {
        Ok(v) => {
            cache.fill((), v.clone(), generation, Instant::now());
            Some(v)
        }
        Err(e) => {
            log_unreadable(ctx, &e);
            None
        }
    }
}

/// A setting the admin page sent cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    /// The setting it is about, or `None` for the whole request.
    pub field: Option<String>,
    /// A sentence for the admin.
    pub message: String,
}

/// What the admin page asked to change, checked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    pub enabled: Option<bool>,
    pub write_enabled: Option<bool>,
}

/// The changes the admin page sent, checked (web `validate`): an object,
/// only known names, booleans.
pub fn validate(changes: &Value) -> Result<Changes, SettingsError> {
    let Some(map) = changes.as_object() else {
        return Err(SettingsError {
            field: None,
            message: "The settings must be sent as a JSON object.".into(),
        });
    };
    if let Some(name) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(SettingsError {
            field: Some(name.clone()),
            message: format!("'{}' is not a device sign-in setting.", name),
        });
    }
    let switch = |name: &str| -> Result<Option<bool>, SettingsError> {
        match map.get(name) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(SettingsError {
                field: Some(name.to_string()),
                message: format!("{} must be true or false.", label(name)),
            }),
        }
    };
    Ok(Changes {
        enabled: switch("enabled")?,
        write_enabled: switch("write_enabled")?,
    })
}

/// Why a save did not happen.
#[derive(Debug)]
pub enum ChangeError {
    Invalid(SettingsError),
    /// Turning it on could not prepare it (its signing key); it stays off.
    NotPrepared,
    /// The table could not be read or written.
    Failed(AppError),
}

impl From<AppError> for ChangeError {
    fn from(e: AppError) -> Self {
        ChangeError::Failed(e)
    }
}

/// Apply what the admin saved (web `change`): check, prepare when turning
/// on (a failure leaves it off), store, audit, then tell the open device
/// sockets when access was taken away (off, or trading off). Saving it on
/// again retries a preparation that failed. Returns `(before, after)`,
/// equal when nothing changed (nothing is written then).
pub fn change(
    ctx: &AppState,
    changes: &Value,
    by: &str,
) -> Result<(DeviceSettings, DeviceSettings), ChangeError> {
    let clean = validate(changes).map_err(ChangeError::Invalid)?;
    let before = load(ctx)?;
    let enabled = clean.enabled.unwrap_or(before.enabled);
    let write_enabled = clean.write_enabled.unwrap_or(before.write_enabled);
    let unchanged = enabled == before.enabled && write_enabled == before.write_enabled;
    let retry = enabled && super::preparation_failed(ctx);
    if unchanged && !retry {
        return Ok((before.clone(), before));
    }
    if enabled && (!before.enabled || retry) {
        super::prepare(ctx).map_err(|_| ChangeError::NotPrepared)?;
    }
    if unchanged {
        return Ok((before.clone(), before));
    }
    let wanted = DeviceSettings {
        enabled,
        write_enabled,
        updated_at: Some(ctx.now().timestamp()),
        updated_by: Some(by.to_string()),
    };
    {
        let conn = ctx.sqlite.conn()?;
        store::settings::write(&conn, &wanted)?;
    }
    // After the commit, never before: a read that overlapped it is not cached.
    ctx.device_auth.settings.clear();
    let after = load(ctx)?;
    audit_change(ctx, &before, &after, by);
    let took_away =
        (before.enabled && !after.enabled) || (before.write_enabled && !after.write_enabled);
    if took_away {
        ctx.device_auth.announce();
    }
    Ok((before, after))
}

fn audit_change(ctx: &AppState, before: &DeviceSettings, after: &DeviceSettings, by: &str) {
    let mut changed = Map::new();
    if before.enabled != after.enabled {
        changed.insert("enabled".into(), json!([before.enabled, after.enabled]));
    }
    if before.write_enabled != after.write_enabled {
        changed.insert(
            "write_enabled".into(),
            json!([before.write_enabled, after.write_enabled]),
        );
    }
    if changed.is_empty() {
        return;
    }
    let mut fields = Map::new();
    fields.insert("by".into(), json!(by));
    fields.insert("changes".into(), Value::Object(changed));
    super::audit::warn(ctx, "settings.changed", None, fields);
}

#[cfg(test)]
mod tests;
