//! A trader with a WhatsApp device linked to OpenAlgo, played by the test:
//! what they type reaches the device's own intake, and what it sends is kept.

use super::telegram_kit::settled;
use crate::agent::chat::tests::{harness, Harness};
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;
use crate::messaging::whatsapp::db::Linking;
use crate::messaging::whatsapp::testkit::{self, receives, receives_as, Phone, Received};
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::sync::Arc;

pub(crate) const ONE: &str = "/agent/api/channels/whatsapp";

pub(crate) struct WhatsApp {
    pub h: Harness,
    pub phone: Arc<Phone>,
}

impl WhatsApp {
    /// A signed-in trader who linked WhatsApp, and whose model answers
    /// `script`.
    pub async fn linked(script: Vec<Reply>) -> WhatsApp {
        let h = harness(script).await;
        let phone = Arc::new(Phone::default());
        phone.connect();
        *h.ctx().messaging.whatsapp.phone.write() = Some(phone.clone());
        let w = WhatsApp { h, phone };
        w.link("trader", "2026-10-02 09:00:00");
        w
    }

    /// Linked, and turned on in the Agent's settings.
    pub async fn on(script: Vec<Reply>) -> WhatsApp {
        let w = WhatsApp::linked(script).await;
        let (s, v) = w.turn_on().await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        w
    }

    /// `owner` links a phone at `when`, and OpenAlgo is connected to it.
    pub fn link(&self, owner: &str, when: &str) -> Linking {
        let linking = testkit::link(self.h.ctx(), owner, when);
        self.phone.runs_as(&linking);
        linking
    }

    pub fn unlink(&self) {
        let conn = self.h.ctx().sqlite.conn().unwrap();
        crate::messaging::whatsapp::db::clear_session(&conn).unwrap();
    }

    pub async fn turn_on(&self) -> (StatusCode, Value) {
        self.h.json("POST", ONE, None).await
    }

    pub async fn switch(&self, to: Value) {
        let (s, v) = self.h.json("PATCH", ONE, Some(to)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
    }

    /// What the settings page reads.
    pub async fn listed(&self) -> Value {
        let (s, v) = self.h.json("GET", "/agent/api/channels", None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].clone()
    }

    pub async fn gets(&self, message: Received) {
        receives(self.h.ctx(), message).await;
    }

    /// A run that was started from `linking` still hands over what its owner
    /// writes to themselves.
    pub async fn says_by(&self, linking: &Linking, text: &str) {
        receives_as(self.h.ctx(), linking, Received::to_self(text)).await;
    }

    /// The trader writes in their chat with themselves.
    pub async fn says(&self, text: &str) {
        self.gets(Received::to_self(text)).await;
    }

    /// What the trader is answered, in one message.
    pub async fn told(&self, text: &str) -> String {
        let before = self.phone.sent().len();
        self.says(text).await;
        self.phone.told(before + 1).await.swap_remove(before)
    }

    pub async fn settled(&self) {
        settled(&self.h, ChannelName::WhatsApp).await;
    }

    /// Trading is on, as the settings page switches it.
    pub async fn trades(&self) {
        self.switch(json!({"trading": true})).await;
    }
}
