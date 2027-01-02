//! Which bot of an app, or which linking of a phone, an account reaches
//! OpenAlgo through.
//!
//! SECURITY: a pairing is of the one it was made through. A connection can
//! outlive its token or its phone: the Telegram bot of a token that was
//! replaced polls on until it is stopped, and a phone that was linked before
//! can come back; a bot of Slack or Discord whose tokens were replaced is
//! followed until its connection has ended. What arrives by such a one is
//! nobody's, and no answer goes out by another one than the account was paired
//! through.

use super::connect::saved;
use super::store::Account;
use super::whatsapp::linked_to;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use crate::messaging::telegram::{api::bot_of, db as telegram};
use crate::messaging::whatsapp::db as whatsapp;
use crate::state::AppState;
use rusqlite::Connection;

/// Whether what `account` writes through is what OpenAlgo is connected to its
/// app as now.
pub(super) fn is_in_use(ctx: &AppState, conn: &Connection, account: &Account) -> Result<bool> {
    let through = match account.app {
        ChannelName::Telegram => {
            let config = telegram::get_bot_config(conn, &ctx.security)?;
            config.token.map(|token| bot_of(&token).to_string())
        }
        ChannelName::WhatsApp => {
            let device = whatsapp::get_config(conn)?;
            linked_to(&device, &account.id).map(|linked| linked.through)
        }
        slack_or_discord => saved::identity(conn, slack_or_discord)?.map(|whose| whose.through()),
    };
    Ok(through.as_ref() == Some(&account.through))
}
