//! The charting terminal's watchlists, per signed-in user (web
//! `blueprints/watchlist.py`), in openalgo.db. Every call names the user,
//! and a list of another user reads as missing.

use crate::db::sqlite::watchlist as store;
use crate::error::{AppError, Result};
use crate::state::AppState;
use crate::trading::chart_sync::canonical::{etag_matches, sha256_hex};
use crate::trading::chart_sync::tree::canonical;
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

pub use store::MAX_ITEMS_PER_LIST;

/// The version of a device's lists reply, named in discovery's
/// `watchlists` block too.
pub const DEVICE_LISTS_VERSION: u32 = 1;

/// A device's read of the account's watchlists: the strong ETag, and the
/// reply's bytes unless the device already has them (a 304).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceListsReply {
    pub etag: String,
    pub body: Option<Vec<u8>>,
}

#[derive(Serialize)]
struct DeviceListsBody<'a> {
    version: u32,
    lists: &'a [store::DeviceList],
}

/// The account's lists as a signed-in device reads them (web
/// `blueprints/watchlist.py::device_lists`), read once on the blocking
/// pool: `{"version": 1, "lists": [{"id", "name", "items": [{"symbol",
/// "exchange"}]}]}` as the web's `json.dumps(ensure_ascii=True,
/// separators=(",", ":"))` writes it, with the strong ETag `"wl1-"` and
/// the first 32 hex characters of its SHA-256, so the tag names the exact
/// reply. When `if_none_match` names it (compared as chart sync compares,
/// `*` included) the body is left out. Lists and symbols only: nothing in
/// it can hold a credential, so, as on the web, it is not searched for
/// one. A read that fails is an error, never no lists.
pub async fn device_lists(
    ctx: &Arc<AppState>,
    user: &str,
    if_none_match: Option<String>,
) -> Result<DeviceListsReply> {
    let (ctx, user) = (ctx.clone(), user.to_string());
    tokio::task::spawn_blocking(move || {
        let conn = ctx.sqlite.conn()?;
        let lists = store::device_lists(&conn, &user)?;
        drop(conn);
        let body = canonical(&DeviceListsBody {
            version: DEVICE_LISTS_VERSION,
            lists: &lists,
        });
        let etag = format!("\"wl1-{}\"", &sha256_hex(&body)[..32]);
        let body = (!etag_matches(if_none_match.as_deref(), &etag)).then(|| body.into_bytes());
        Ok(DeviceListsReply { etag, body })
    })
    .await
    .map_err(|e| AppError::Internal(format!("device watchlists task: {}", e)))?
}

/// The user's lists with their instruments.
pub fn lists(ctx: &AppState, user: &str) -> Result<Vec<Value>> {
    let c = ctx.sqlite.conn()?;
    store::lists(&c, user)
}

/// Create a list, optionally with `(symbol, exchange)` items. `None`: the
/// name is taken or the user has as many lists as allowed.
pub fn create(
    ctx: &AppState,
    user: &str,
    name: &str,
    items: &[(String, String)],
) -> Result<Option<Value>> {
    let c = ctx.sqlite.conn()?;
    store::create(&c, user, name, items)
}

/// Rename a list. `false`: no such list, or the name is taken.
pub fn rename(ctx: &AppState, user: &str, id: i64, name: &str) -> Result<bool> {
    let c = ctx.sqlite.conn()?;
    store::rename(&c, user, id, name)
}

/// Delete a list. `false`: no such list.
pub fn delete(ctx: &AppState, user: &str, id: i64) -> Result<bool> {
    let c = ctx.sqlite.conn()?;
    store::delete(&c, user, id)
}

/// Remove every instrument from a list. `false`: no such list.
pub fn clear(ctx: &AppState, user: &str, id: i64) -> Result<bool> {
    let c = ctx.sqlite.conn()?;
    store::clear(&c, user, id)
}

/// Add an instrument (an existing one is answered as it is). `None`: no
/// such list, or it is full.
pub fn add_item(
    ctx: &AppState,
    user: &str,
    id: i64,
    symbol: &str,
    exchange: &str,
) -> Result<Option<Value>> {
    let c = ctx.sqlite.conn()?;
    store::add_item(&c, user, id, symbol, exchange)
}

/// Remove an instrument. `false`: no such list or instrument.
pub fn remove_item(ctx: &AppState, user: &str, id: i64, item_id: i64) -> Result<bool> {
    let c = ctx.sqlite.conn()?;
    store::remove_item(&c, user, id, item_id)
}

/// Put a list's instruments in `order` (item ids). `false`: no such list.
pub fn reorder(ctx: &AppState, user: &str, id: i64, order: &[i64]) -> Result<bool> {
    let c = ctx.sqlite.conn()?;
    store::reorder(&c, user, id, order)
}
