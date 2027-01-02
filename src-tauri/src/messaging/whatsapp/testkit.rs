//! A WhatsApp device played by a test, in place of the connected client.

use super::db::{self, Linking};
use super::files::ForOwner;
use super::incoming::{on_message, Incoming, Intake, Own};
use super::stop_notices::Link;
use super::{Report, Run, WhatsAppService};
use crate::state::AppState;
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch, Semaphore};
use tokio_util::sync::CancellationToken;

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

/// `owner` links a phone at `when`, in place of the one linked before.
pub(crate) fn link(app: &AppState, owner: &str, when: &str) -> Linking {
    let conn = app.sqlite.conn().unwrap();
    let who = db::Owner {
        own_jid: Some(SELF),
        own_phone: Some("919800000000"),
        owner_user_id: None,
        owner_username: Some(owner),
    };
    db::save_session(&conn, &app.security, b"no session", &who, app.now()).unwrap();
    conn.execute(
        "UPDATE whatsapp_config SET is_active = 1, paired_at = ?1 WHERE id = 1",
        [when],
    )
    .unwrap();
    db::get_config(&conn).unwrap().linking().unwrap()
}

/// A run of the bot that has no connection and keeps trying, until it is
/// ended.
pub(crate) struct Trying {
    cancel: CancellationToken,
    /// It ends once it is cancelled and let go.
    let_go: Arc<Semaphore>,
}

impl Trying {
    pub(crate) fn is_told_to_end(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub(crate) fn let_go(&self) {
        self.let_go.add_permits(1);
    }
}

impl WhatsAppService {
    /// A run started from `linking`, which has lost its connection.
    pub(crate) async fn tries_as(&self, linking: &Linking) -> Trying {
        let trying = Trying {
            cancel: CancellationToken::new(),
            let_go: Arc::new(Semaphore::new(0)),
        };
        let (cancel, let_go) = (trying.cancel.clone(), trying.let_go.clone());
        let join = tokio::spawn(async move {
            cancel.cancelled().await;
            let _ = let_go.acquire().await;
        });
        self.tasks.lock().await.bot = Some(Run {
            cancel: trying.cancel.clone(),
            join,
            linking: Some(linking.clone()),
        });
        trying
    }
}

/// The device that is linked now gets `message`, and its worker does what
/// there is to do.
pub(crate) async fn receives(app: &Arc<AppState>, message: Received) {
    let linking = WhatsAppService::config(app).linking().unwrap_or_default();
    receives_as(app, &linking, message).await;
}

/// As [`receives`], by a run that was started from `linking`.
pub(crate) async fn receives_as(app: &Arc<AppState>, linking: &Linking, message: Received) {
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
    let (jobs, mut waiting) = mpsc::channel(4);
    let intake = Intake {
        jobs,
        linking: linking.clone(),
    };
    on_message(app, &own, &intake, message);
    while let Ok(job) = waiting.try_recv() {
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
    /// The linking its client is of.
    linking: Mutex<Linking>,
    sent: Mutex<Vec<String>>,
    /// The files sent: the name, the type, how many bytes and what is said of
    /// each.
    files: Mutex<Vec<(String, String, usize, String)>>,
    /// How many uploads began, and what they wait for where they are slow.
    uploads: watch::Sender<usize>,
    slow: Mutex<Option<Arc<Semaphore>>>,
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

    /// It is the client of a run that was started from `linking`.
    pub(crate) fn runs_as(&self, linking: &Linking) {
        *self.linking.lock() = linking.clone();
    }

    pub(super) fn linking(&self) -> Linking {
        self.linking.lock().clone()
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

    /// An upload takes, from now on, until the test lets it go.
    pub(crate) fn is_slow(&self) -> Arc<Semaphore> {
        let let_go = Arc::new(Semaphore::new(0));
        *self.slow.lock() = Some(let_go.clone());
        let_go
    }

    pub(crate) async fn uploads(&self, n: usize) {
        let mut uploads = self.uploads.subscribe();
        let enough = uploads.wait_for(|uploads| *uploads >= n);
        let waited = tokio::time::timeout(Duration::from_secs(20), enough).await;
        assert!(waited.is_ok(), "{} uploads", n);
    }

    /// How many uploads began.
    pub(crate) fn uploading(&self) -> usize {
        *self.uploads.borrow()
    }

    pub(super) async fn take_file(
        &self,
        linking: &Linking,
        file: ForOwner,
        goes_on: impl std::future::Future<Output = bool>,
    ) -> Result<(), &'static str> {
        if self.linking() != *linking {
            return Err("another phone");
        }
        self.uploads.send_modify(|n| *n += 1);
        let slow = self.slow.lock().clone();
        if let Some(let_go) = slow {
            let _ = let_go.acquire().await;
        }
        if !goes_on.await {
            return Err("it is for nobody there any more");
        }
        let sent = (file.name, file.mime.into(), file.bytes.len(), file.caption);
        self.files.lock().push(sent);
        Ok(())
    }

    /// The files sent, in order.
    pub(crate) fn files(&self) -> Vec<(String, String, usize, String)> {
        self.files.lock().clone()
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
