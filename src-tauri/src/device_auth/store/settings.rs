//! `device_auth_settings`: one row (`id` 1), or none for the defaults.

use crate::device_auth::settings::DeviceSettings;
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// The stored row, or `None` when nothing was ever saved.
pub fn read(conn: &Connection) -> Result<Option<DeviceSettings>> {
    Ok(conn
        .query_row(
            "SELECT enabled, write_enabled, updated_at, updated_by
               FROM device_auth_settings WHERE id = 1",
            [],
            |r| {
                Ok(DeviceSettings {
                    enabled: r.get::<_, i64>(0)? != 0,
                    write_enabled: r.get::<_, i64>(1)? != 0,
                    updated_at: r.get(2)?,
                    updated_by: r.get(3)?,
                })
            },
        )
        .optional()?)
}

/// Write the row, both switches and who saved when, in one statement.
pub fn write(conn: &Connection, s: &DeviceSettings) -> Result<()> {
    conn.execute(
        "INSERT INTO device_auth_settings (id, enabled, write_enabled, updated_at, updated_by)
         VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled,
             write_enabled = excluded.write_enabled, updated_at = excluded.updated_at,
             updated_by = excluded.updated_by",
        params![s.enabled, s.write_enabled, s.updated_at, s.updated_by],
    )?;
    Ok(())
}
