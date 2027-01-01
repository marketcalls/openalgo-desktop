//! Whether a run has read text from outside OpenAlgo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Noted from the start where the question carries a file, and else once a tool
/// of the run answered with a web page, a search result, a connector's answer
/// or a page of an uploaded skill (`untrusted::is_from_outside`). From then on
/// a change to what a bot keeps for good, and a save at any approval level,
/// waits for the trader (`bots::lasting`): such a text may have told the model
/// what to keep. Every copy of a run's context shares it.
#[derive(Debug, Clone, Default)]
pub struct OutsideText(Arc<AtomicBool>);

impl OutsideText {
    /// What a run has read before its first call.
    pub fn from_the_start(read: bool) -> OutsideText {
        OutsideText(Arc::new(AtomicBool::new(read)))
    }

    pub fn note(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn was_read(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
