//! Whether the chat shows the pages a connector's tools come with (MCP Apps).
//! On until the trader says otherwise. It is no part of what reaches the
//! connector, so a chat under way goes on when it is switched.

use super::{find, module_row, write, GONE};
use crate::agent::conversations::store::stamp;
use crate::agent::reply::Refusal;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};

/// Migration `176_agent_mcp_show_views`. Nothing saved means shown, as in the
/// web's column.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_mcp_server", "show_views", "INTEGER")
}

/// Switch the pages of a connector, a module's server included.
pub fn set_shown(app: &AppState, key: &str, shown: bool) -> std::result::Result<(), Refusal> {
    write(app, "switch the views of", |conn| {
        module_row(app, conn, key)?;
        find(conn, key)?.ok_or_else(|| Refusal::new(404, GONE, None))?;
        conn.execute(
            "UPDATE ag_mcp_server SET show_views = ?2, updated_at = ?3 WHERE key = ?1",
            params![key, (!shown).then_some(false), stamp(app.now())],
        )?;
        Ok(())
    })
}
