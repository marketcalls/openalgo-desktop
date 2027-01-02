//! What connectors answered the views of a chat, kept a while for each
//! view's next reads: a view that reads again every five seconds asks its
//! connector once a minute (the web's `view_connectors.CACHE_TTL_S`).

use super::errors::McpError;
use crate::cache::TtlCache;
use std::sync::Arc;
use std::time::Duration;

/// How long an answer is kept.
pub const KEPT_FOR: Duration = Duration::from_secs(60);

/// How many are kept at once. Each is at most as long as a view may be given
/// (`agent::views::read::MAX_ANSWER_CHARS`).
const AT_ONCE: usize = 32;

/// What came of asking.
#[derive(Debug, Clone)]
pub enum Answered {
    Text(Arc<String>),
    /// More than a view may be given.
    TooLarge,
    Failed(McpError),
}

/// One answer and when it came, in epoch seconds.
#[derive(Debug, Clone)]
pub struct ViewRead {
    pub answered: Answered,
    pub as_of: f64,
}

/// The kept answers, each under its chat and the exact request.
pub type ViewReads = TtlCache<String, ViewRead>;

pub(super) fn view_reads() -> ViewReads {
    TtlCache::new(AT_ONCE, KEPT_FOR)
}
