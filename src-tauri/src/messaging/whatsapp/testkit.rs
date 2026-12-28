//! A WhatsApp device played by a test, in place of the connected client.

use super::stop_notices::Link;
use super::Report;
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// Connected when the test says so; keeps what it was given to send.
#[derive(Default)]
pub(crate) struct Phone {
    logged_in: AtomicBool,
    synced: AtomicBool,
    asked: AtomicUsize,
    lost: AtomicUsize,
    sent: Mutex<Vec<String>>,
}

#[async_trait]
impl Link for Phone {
    fn is_logged_in(&self) -> bool {
        self.logged_in.load(Ordering::SeqCst)
    }

    async fn wait_for_connected(&self, _timeout: Duration) -> bool {
        self.answers() && self.synced.load(Ordering::SeqCst)
    }
}

impl Phone {
    pub(crate) fn connect(&self) {
        self.log_in();
        self.finish_sync();
    }

    /// WhatsApp takes the login; what came while the device was away is
    /// still on its way, and until it is there a message is not sent.
    pub(crate) fn log_in(&self) {
        self.logged_in.store(true, Ordering::SeqCst);
    }

    pub(crate) fn finish_sync(&self) {
        self.synced.store(true, Ordering::SeqCst);
    }

    /// Whether it is there, as the service asks it.
    pub(super) fn answers(&self) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.logged_in.load(Ordering::SeqCst)
    }

    /// How many messages ran out of time because it was not ready yet.
    pub(crate) fn lost(&self) -> usize {
        self.lost.load(Ordering::SeqCst)
    }

    /// How often it was asked whether it can send.
    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    pub(super) fn send(&self, to: &[String], text: &str) -> Report {
        if !self.synced.load(Ordering::SeqCst) {
            self.lost.fetch_add(1, Ordering::SeqCst);
            return Report {
                failed: vec![json!({"to": to, "error": "send timeout"})],
                ..Report::default()
            };
        }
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
