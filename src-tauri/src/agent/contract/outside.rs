//! Whether a run has read text from outside OpenAlgo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Noted once a tool of the run answered with a web page, a search result or
/// a connector's answer (`untrusted::is_third_party`). From then on a change
/// to what a bot keeps for good waits for the trader (`bots::lasting`): such a
/// text may have told the model what to keep. Every copy of a run's context
/// shares it.
#[derive(Debug, Clone, Default)]
pub struct OutsideText(Arc<AtomicBool>);

impl OutsideText {
    pub fn note(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn was_read(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
