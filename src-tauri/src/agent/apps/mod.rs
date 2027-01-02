//! A connector's own page in the chat (MCP Apps, openalgo#2816; the web's
//! `mcp_app_store.py`, `mcp_app_approvals.py` and `blueprints/agent_apps.py`).
//!
//! A tool of a connector may come with a page that shows its answer. The page
//! is a stranger's program, so everything here is about what it cannot do:
//!
//! - [`store`]: the pages and what each call gave them, kept with their chat.
//! - [`policy`]: what a page may load and talk to. Never OpenAlgo itself.
//! - [`serving`]: the frame it runs in, and how the chat gets the page.
//! - [`reach`]: whether a page still on the screen reaches its connector.
//! - [`requests`]: what it asks of that connector, and of nothing else.
//! - [`approvals`]: the trader's answer to one call of a tool that asks first.
//! - [`link`]: whether the trader is asked to open a link of a page.
//!
//! What the tool answers and its page are read in `agent::mcp`
//! (`mcp::apps`, `mcp::client::pages`), and `agent::tools::mcp::page` shows
//! one in an answer.

pub mod approvals;
pub mod link;
pub mod policy;
pub mod reach;
pub mod requests;
pub mod serving;
pub mod store;
#[cfg(test)]
mod tests;

use crate::agent::media::file::remove_folder;
use crate::state::AppState;
use approvals::Approvals;
use parking_lot::Mutex;
use tokio::sync::Semaphore;

/// The requests of pages that run at the same time, of every chat. One more
/// is refused, never queued: a page asks again.
const AT_ONCE: usize = 8;

/// The pages of the chats.
pub struct Apps {
    approvals: Approvals,
    asking: Semaphore,
    /// Held while a page is written, and while the start tidies: two answers
    /// may keep the same one, and an empty folder may be about to be filled.
    writing: Mutex<()>,
}

impl Default for Apps {
    fn default() -> Apps {
        Apps {
            approvals: Approvals::default(),
            asking: Semaphore::new(AT_ONCE),
            writing: Mutex::new(()),
        }
    }
}

impl Apps {
    /// A chat was deleted, its rows with it.
    pub fn forget_chat(&self, app: &AppState, chat: i64) {
        remove_folder(&store::folder(&app.data_dir, chat));
    }

    /// The account was reset or started fresh, every row with it.
    pub fn forget_all(&self, app: &AppState) {
        self.signed_out();
        remove_folder(&store::root(&app.data_dir));
    }

    /// The trader signed out: what they were asked is no longer open.
    pub fn signed_out(&self) {
        self.approvals.clear();
    }
}
