//! A WhatsApp device played by a test, in place of the connected client.

use super::Report;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Connected when the test says so; keeps what it was given to send.
#[derive(Default)]
pub(crate) struct Phone {
    connected: AtomicBool,
    asked: AtomicUsize,
    sent: Mutex<Vec<String>>,
}

impl Phone {
    pub(crate) fn connect(&self) {
        self.connected.store(true, Ordering::SeqCst);
    }

    /// Whether it can send now, as the service asks it.
    pub(super) fn answers(&self) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.connected.load(Ordering::SeqCst)
    }

    /// How often it was asked whether it can send.
    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    pub(super) fn send(&self, to: &[String], text: &str) -> Report {
        self.sent.lock().push(text.to_string());
        Report {
            sent: vec![to.first().cloned().unwrap_or_default()],
            ..Report::default()
        }
    }

    /// The messages sent, in order.
    pub(crate) fn sent(&self) -> Vec<String> {
        self.sent.lock().clone()
    }
}
