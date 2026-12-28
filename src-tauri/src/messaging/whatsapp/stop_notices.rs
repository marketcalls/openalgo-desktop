//! Messages about a scalping stop, which wait for WhatsApp to connect (web
//! `WhatsAppAlertService._send_stop_notices`): after a restart OpenAlgo finds
//! a stop that needs the trader before the device is back. An order alert
//! does not wait: it is dropped while WhatsApp is away, as before.
//!
//! One task sends them, one after the other, in the order they came. Each
//! waits at most [`CONNECT_WAIT`] from when it came, so one that is dropped
//! holds up no later one, and nobody waits for it: the alert subscriber goes
//! on to the next event at once. A message leaves the queue before it is
//! sent and is sent once, whatever comes of it, so none arrives twice.
//!
//! "Connected" is what the library calls it: WhatsApp has taken the login and
//! handed over what came while the device was away. Until then the library
//! holds a message back, maybe for longer than one send may take, so a login
//! alone does not end the wait.

use crate::state::AppState;
use async_trait::async_trait;
use futures_util::FutureExt;
use parking_lot::Mutex;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use whatsapp_rust::Client;

/// Longest a message waits for WhatsApp to connect (web
/// `CONNECT_WAIT_SECONDS`).
const CONNECT_WAIT: Duration = Duration::from_secs(120);
/// How often the device is asked whether it has connected.
const ASK_EVERY: Duration = Duration::from_secs(1);
/// Most messages waiting at once; one more is dropped.
const MAX_WAITING: usize = 100;

struct Notice {
    /// Empty: the paired device itself.
    to: Vec<String>,
    text: String,
    wait_until: Instant,
}

/// What the library's client says of its connection.
#[async_trait]
pub(super) trait Link: Send + Sync {
    fn is_logged_in(&self) -> bool;
    async fn wait_for_connected(&self, timeout: Duration) -> bool;
}

#[async_trait]
impl Link for Client {
    fn is_logged_in(&self) -> bool {
        self.is_connected() && Client::is_logged_in(self)
    }

    async fn wait_for_connected(&self, timeout: Duration) -> bool {
        Client::wait_for_connected(self, timeout).await.is_ok()
    }
}

/// How far WhatsApp has come.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Connection {
    Away,
    /// The library may still hold a message back.
    LoggedIn,
    Ready,
}

impl Connection {
    pub(super) async fn of(link: &impl Link) -> Self {
        if link.wait_for_connected(Duration::ZERO).await {
            Self::Ready
        } else if link.is_logged_in() {
            Self::LoggedIn
        } else {
            Self::Away
        }
    }
}

/// What the messages go out on.
#[async_trait]
trait Device: Send + Sync {
    async fn connection(&self) -> Connection;
    /// Send once; whether WhatsApp took it.
    async fn send(&self, to: &[String], text: &str) -> bool;
}

/// The device this app is paired as.
struct Paired(Weak<AppState>);

#[async_trait]
impl Device for Paired {
    async fn connection(&self) -> Connection {
        match self.0.upgrade() {
            Some(ctx) => ctx.messaging.whatsapp.connection().await,
            None => Connection::Away,
        }
    }

    async fn send(&self, to: &[String], text: &str) -> bool {
        let Some(ctx) = self.0.upgrade() else {
            return false;
        };
        let report = ctx.messaging.whatsapp.send(&ctx, to, text).await;
        !report.sent.is_empty()
    }
}

/// The queue; its task starts with the first message.
#[derive(Default)]
pub(super) struct StopNotices {
    queue: Mutex<Option<mpsc::Sender<Notice>>>,
}

impl StopNotices {
    pub(super) fn send(&self, ctx: &Arc<AppState>, to: Vec<String>, text: String) {
        let mut queue = self.queue.lock();
        let queue = queue.get_or_insert_with(|| {
            let (tx, waiting) = mpsc::channel(MAX_WAITING);
            ctx.spawn(send_in_order(Paired(Arc::downgrade(ctx)), waiting));
            tx
        });
        add(queue, to, text);
    }
}

fn add(queue: &mpsc::Sender<Notice>, to: Vec<String>, text: String) {
    let wait_until = Instant::now() + CONNECT_WAIT;
    let notice = Notice {
        to,
        text,
        wait_until,
    };
    if queue.try_send(notice).is_err() {
        tracing::warn!(
            "A WhatsApp message about a stop was dropped: {} are waiting already, or the app is closing",
            MAX_WAITING
        );
    }
}

async fn send_in_order(device: impl Device, mut waiting: mpsc::Receiver<Notice>) {
    while let Some(notice) = waiting.recv().await {
        if !connects(&device, notice.wait_until).await {
            tracing::warn!(
                "A WhatsApp message about a stop was dropped: WhatsApp did not connect within {} s",
                CONNECT_WAIT.as_secs()
            );
            continue;
        }
        let sent = AssertUnwindSafe(device.send(&notice.to, &notice.text));
        if !matches!(sent.catch_unwind().await, Ok(true)) {
            tracing::warn!("A WhatsApp message about a stop was not sent");
        }
    }
}

/// Whether the device is connected, now or before `wait_until`. A device that
/// is logged in and no further by then gets the message all the same: the
/// library may never call it connected, though it can send.
async fn connects(device: &impl Device, wait_until: Instant) -> bool {
    loop {
        let connection = device.connection().await;
        if connection == Connection::Ready {
            return true;
        }
        if Instant::now() >= wait_until {
            return connection == Connection::LoggedIn;
        }
        tokio::time::sleep(ASK_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A device that logs in and connects so long after the test's start, and
    /// what it sent, each with the second it went out.
    struct Phone {
        started: Instant,
        logs_in: Duration,
        after: Duration,
        asked: AtomicUsize,
        sent: Mutex<Vec<(String, u64)>>,
    }

    #[async_trait]
    impl Device for Arc<Phone> {
        async fn connection(&self) -> Connection {
            self.asked.fetch_add(1, Ordering::SeqCst);
            match self.started.elapsed() {
                t if t >= self.after => Connection::Ready,
                t if t >= self.logs_in => Connection::LoggedIn,
                _ => Connection::Away,
            }
        }

        async fn send(&self, _to: &[String], text: &str) -> bool {
            assert_ne!(text, "breaks", "a message whose send panics");
            let when = self.started.elapsed().as_secs();
            self.sent.lock().push((text.into(), when));
            text != "refused"
        }
    }

    impl Phone {
        fn sent(&self) -> Vec<(String, u64)> {
            self.sent.lock().clone()
        }
    }

    fn phone(after: f64) -> (Arc<Phone>, mpsc::Sender<Notice>) {
        phone_logged_in(after, after)
    }

    fn phone_logged_in(logs_in: f64, after: f64) -> (Arc<Phone>, mpsc::Sender<Notice>) {
        let phone = Arc::new(Phone {
            started: Instant::now(),
            logs_in: Duration::from_secs_f64(logs_in),
            after: Duration::from_secs_f64(after),
            asked: AtomicUsize::new(0),
            sent: Mutex::new(Vec::new()),
        });
        let (tx, waiting) = mpsc::channel(MAX_WAITING);
        tokio::spawn(send_in_order(phone.clone(), waiting));
        (phone, tx)
    }

    async fn pass(secs: f64) {
        tokio::time::sleep(Duration::from_secs_f64(secs)).await;
    }

    fn told(rows: &[(&str, u64)]) -> Vec<(String, u64)> {
        rows.iter().map(|(t, s)| (t.to_string(), *s)).collect()
    }

    /// Web test_scalping_stop_alerts.py::
    /// test_a_notice_about_a_stop_waits_until_whatsapp_has_connected
    #[tokio::test(start_paused = true)]
    async fn a_message_waits_until_whatsapp_has_connected_and_goes_out_once() {
        for after in [0u32, 8, 100] {
            let (phone, queue) = phone(f64::from(after));
            add(&queue, Vec::new(), "needs you".into());
            pass(300.0).await;
            let want = told(&[("needs you", u64::from(after))]);
            assert_eq!(phone.sent(), want);
        }
    }

    /// What came while the device was away can take WhatsApp longer than one
    /// send may take: that time is part of the 120 s, not of the send.
    #[tokio::test(start_paused = true)]
    async fn a_login_alone_does_not_end_the_wait() {
        let (phone, queue) = phone_logged_in(5.0, 90.0);
        add(&queue, Vec::new(), "needs you".into());
        pass(300.0).await;
        assert_eq!(phone.sent(), told(&[("needs you", 90)]));
    }

    /// The library does not say it is connected when its first copy of the
    /// account's settings failed. The message is tried once at the end.
    #[tokio::test(start_paused = true)]
    async fn a_device_that_stays_logged_in_only_is_tried_once_at_the_end() {
        let (phone, queue) = phone_logged_in(5.0, 1e6);
        add(&queue, Vec::new(), "needs you".into());
        pass(1000.0).await;
        assert_eq!(phone.sent(), told(&[("needs you", 120)]));
    }

    /// Web ::test_the_notices_that_wait_for_whatsapp_arrive_in_order
    #[tokio::test(start_paused = true)]
    async fn the_messages_that_wait_arrive_in_order() {
        let (phone, queue) = phone(8.2);
        for (wait, text) in [(0.0, "first"), (0.5, "second"), (0.7, "third")] {
            pass(wait).await;
            add(&queue, Vec::new(), text.into());
        }
        pass(30.0).await;
        assert_eq!(
            phone.sent(),
            told(&[("first", 9), ("second", 9), ("third", 9)])
        );
        add(&queue, Vec::new(), "fourth".into());
        pass(1.0).await;
        assert_eq!(phone.sent().len(), 4);
    }

    /// Web ::test_a_notice_that_fails_holds_up_no_later_one, and no failed
    /// one is tried again.
    #[tokio::test(start_paused = true)]
    async fn a_message_that_fails_holds_up_no_later_one() {
        let (phone, queue) = phone(0.0);
        for text in ["breaks", "refused", "third"] {
            add(&queue, Vec::new(), text.into());
        }
        pass(300.0).await;
        assert_eq!(phone.sent(), told(&[("refused", 0), ("third", 0)]));
    }

    /// Web ::test_a_notice_about_a_stop_is_dropped_when_whatsapp_stays_away,
    /// each after its own 120 s.
    #[tokio::test(start_paused = true)]
    async fn a_message_is_dropped_120_s_after_it_came() {
        let (phone, queue) = phone(150.0);
        add(&queue, Vec::new(), "at 0".into());
        pass(100.0).await;
        add(&queue, Vec::new(), "at 100".into());
        pass(500.0).await;
        assert_eq!(phone.sent(), told(&[("at 100", 150)]));
        let asked = phone.asked.load(Ordering::SeqCst);
        pass(500.0).await;
        assert_eq!(phone.asked.load(Ordering::SeqCst), asked, "asks no more");
    }

    #[tokio::test(start_paused = true)]
    async fn no_more_than_a_hundred_wait() {
        let (phone, queue) = phone(5.0);
        for n in 0..MAX_WAITING + 50 {
            add(&queue, Vec::new(), n.to_string());
        }
        pass(60.0).await;
        let sent = phone.sent();
        assert_eq!(sent.len(), MAX_WAITING);
        assert_eq!((&*sent[0].0, &*sent[MAX_WAITING - 1].0), ("0", "99"));
    }
}
