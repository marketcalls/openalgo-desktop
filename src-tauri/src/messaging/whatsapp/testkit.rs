//! A WhatsApp device played by a test, in place of the connected client.

use super::incoming::{on_message, Incoming, Own};
use super::stop_notices::Link;
use super::Report;
use crate::state::AppState;
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// The owner's chat with themselves, by either of the account's names, and
/// which of the account's devices OpenAlgo is.
pub(crate) const SELF: &str = "919800000000@s.whatsapp.net";
pub(crate) const SELF_HIDDEN: &str = "1000@lid";
pub(crate) const HERE: u16 = 7;

/// A message, as WhatsApp hands it to the device.
#[derive(Debug, Clone)]
pub(crate) struct Received {
    pub from_me: bool,
    pub group: bool,
    /// The sender's device it was typed on; 0 is the phone.
    pub device: u16,
    pub chat: &'static str,
    pub text: String,
    pub typed: bool,
}

impl Received {
    /// What the owner types on their phone in the chat with themselves.
    pub(crate) fn to_self(text: &str) -> Received {
        Received {
            from_me: true,
            group: false,
            device: 0,
            chat: SELF,
            text: text.into(),
            typed: true,
        }
    }
}

/// The device gets `message`, and its worker does what there is to do.
pub(crate) async fn receives(app: &Arc<AppState>, message: Received) {
    let own = Own {
        jids: vec![SELF.into(), SELF_HIDDEN.into()],
        device: Some(HERE),
    };
    let message = Incoming {
        is_from_me: message.from_me,
        is_group: message.group,
        sender: if message.from_me { SELF } else { message.chat }.into(),
        device: message.device,
        chat: message.chat.into(),
        text: message.text,
        typed: message.typed,
    };
    let (worker, mut jobs) = mpsc::channel(4);
    on_message(app, &own, &worker, message);
    while let Ok(job) = jobs.try_recv() {
        job.run(app).await;
    }
}

/// Connected when the test says so; keeps what it was given to send.
#[derive(Default)]
pub(crate) struct Phone {
    logged_in: AtomicBool,
    synced: AtomicBool,
    asked: AtomicUsize,
    lost: AtomicUsize,
    sent: Mutex<Vec<String>>,
    /// How many were sent, for a test to wait on.
    count: watch::Sender<usize>,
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
        let count = {
            let mut sent = self.sent.lock();
            sent.push(text.to_string());
            sent.len()
        };
        self.count.send_replace(count);
        Report {
            sent: vec![to.first().cloned().unwrap_or_default()],
            ..Report::default()
        }
    }

    /// The messages sent, in order, once there are `n`.
    pub(crate) async fn told(&self, n: usize) -> Vec<String> {
        let mut count = self.count.subscribe();
        let all = count.wait_for(|sent| *sent >= n);
        let waited = tokio::time::timeout(Duration::from_secs(20), all).await;
        assert!(
            waited.is_ok(),
            "{} of {} messages: {:?}",
            self.sent().len(),
            n,
            self.sent()
        );
        self.sent()
    }

    /// The messages sent, in order.
    pub(crate) fn sent(&self) -> Vec<String> {
        self.sent.lock().clone()
    }
}
