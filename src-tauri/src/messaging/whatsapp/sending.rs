//! What is sent through the connected client: a message to the owner or a
//! number, an alert of an order, a notice and a broadcast.

use super::db::{self, Linking};
use super::{Report, Up, WhatsAppService};
use crate::events::OrderMeta;
use crate::messaging::alerts;
use crate::messaging::channels::bots::render_whatsapp;
use crate::messaging::channels::formatting::{build_message, AlertMessage};
use crate::messaging::format::redact_phone;
use crate::state::AppState;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use whatsapp_rust::Jid;

/// Most recipients one send reaches (web `MAX_RECIPIENTS`).
const MAX_RECIPIENTS: usize = 5;
pub(super) const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// Why a message for one linked account does not go through the client of
/// another.
pub(super) const ANOTHER_PHONE: &str = "Another WhatsApp account is linked now.";

impl WhatsAppService {
    /// Web `send_sync`. `to` empty means the paired device itself.
    pub async fn send(&self, ctx: &AppState, to: &[String], text: &str) -> Report {
        self.send_by(ctx, None, to, text).await
    }

    /// To the chat with themselves of who linked the phone as `linking`.
    ///
    /// SECURITY: through a client of that linking only. Another phone's would
    /// take the message to another account.
    pub(crate) async fn send_to_owner(
        &self,
        ctx: &AppState,
        linking: &Linking,
        text: &str,
    ) -> Report {
        self.send_by(ctx, Some(linking), &[], text).await
    }

    /// Send through the client that is connected, where it is of `only`.
    async fn send_by(
        &self,
        ctx: &AppState,
        only: Option<&Linking>,
        to: &[String],
        text: &str,
    ) -> Report {
        let is_meant = |up: &Linking| only.is_none_or(|only| only == up);
        self.sent.add(text, ctx.now());
        #[cfg(test)]
        if let Some(phone) = &*self.phone.read() {
            return match is_meant(&phone.linking()) {
                true => phone.send(to, text),
                false => Report::failed_all(ANOTHER_PHONE),
            };
        }
        let up = self.client.read().clone();
        let Some(Up { client, linking }) = up.filter(|_| self.is_running()) else {
            tracing::warn!("WhatsApp send: bot not running, dropping message");
            return Report::failed_all(self.unavailable_reason().unwrap_or("Bot not connected"));
        };
        if !is_meant(&linking) {
            tracing::warn!("A message for a WhatsApp account that is not connected is not sent");
            return Report::failed_all(ANOTHER_PHONE);
        }
        let mut report = Report::default();
        let mut targets: Vec<String> = to.iter().filter(|s| !s.is_empty()).cloned().collect();
        if targets.is_empty() {
            // What is for one linking goes to its client's own account, not to
            // the one that is linked by now.
            let stored = Self::config(ctx).own_jid.filter(|_| only.is_none());
            let own = stored.or_else(|| client.get_pn().map(|j| j.to_non_ad_string()));
            match own {
                Some(j) => targets.push(j),
                None => {
                    report
                        .failed
                        .push(json!({"to": "<self>", "error": "No recipient resolved"}));
                    return report;
                }
            }
        }
        if targets.len() > MAX_RECIPIENTS {
            report.skipped = targets.len() - MAX_RECIPIENTS;
            targets.truncate(MAX_RECIPIENTS);
        }
        for jid_s in targets {
            let jid: Jid = match jid_s.parse() {
                Ok(j) => j,
                Err(_) => {
                    report.failed.push(
                        json!({"to": jid_s, "error": "This is not a valid WhatsApp number."}),
                    );
                    continue;
                }
            };
            match tokio::time::timeout(SEND_TIMEOUT, client.send_text(jid, text)).await {
                Ok(Ok(_)) => {
                    tracing::info!("WhatsApp message sent to {}", redact_phone(&jid_s));
                    report.sent.push(jid_s);
                }
                Ok(Err(e)) => {
                    tracing::error!("WhatsApp send to {} failed: {}", redact_phone(&jid_s), e);
                    report.failed.push(json!({"to": jid_s,
                        "error": "WhatsApp did not accept the message. Check the number and that the device is still linked."}));
                }
                Err(_) => {
                    report
                        .failed
                        .push(json!({"to": jid_s, "error": "send timeout"}));
                }
            }
        }
        report
    }

    /// Web `send_alert_sync`: true when at least one recipient got it;
    /// dropped (not queued) while the bot cannot send.
    pub async fn send_alert(&self, ctx: &AppState, to: &[String], text: &str) -> bool {
        if !self.is_ready(ctx) {
            tracing::debug!("WhatsApp alert dropped: bot not paired or connected");
            return false;
        }
        !self.send(ctx, to, text).await.sent.is_empty()
    }

    /// Web `send_order_alert`: to the paired owner, plus a linked user.
    pub async fn send_order_alert(&self, ctx: &AppState, meta: &OrderMeta) {
        let message = build_message(
            &meta.api_type,
            &meta.request_data,
            &meta.response_data,
            alerts::is_analyze(meta),
            &alerts::local_time(ctx),
        );
        let text = render_whatsapp(&message);
        for to in Self::alert_recipients(ctx) {
            self.send_alert(ctx, &to, &text).await;
        }
    }

    /// An alert that the trader has to act on (a scalping stop, something in
    /// the Inbox), to those an order alert goes to: it waits for WhatsApp to
    /// connect, and the caller does not wait for it.
    pub fn send_notice(&self, ctx: &Arc<AppState>, message: &AlertMessage) {
        let text = render_whatsapp(message);
        for to in Self::alert_recipients(ctx) {
            self.stop_notices.send(ctx, to, text.clone());
        }
    }

    /// Who the trader's alerts go to, one send each: the paired owner (no
    /// address: the device itself), and a linked user.
    fn alert_recipients(ctx: &AppState) -> Vec<Vec<String>> {
        let mut recipients = Vec::new();
        let Some(username) = crate::messaging::account_username(ctx) else {
            return recipients;
        };
        let cfg = Self::config(ctx);
        if cfg.is_paired && cfg.owner_username.as_deref() == Some(username.as_str()) {
            recipients.push(Vec::new());
        }
        let linked = ctx
            .sqlite
            .conn()
            .and_then(|c| db::get_user_by_username(&c, &username))
            .ok()
            .flatten();
        if let Some(u) = linked.filter(|u| u.notifications_enabled) {
            recipients.push(vec![u.whatsapp_jid]);
        }
        recipients
    }

    /// Fan a message out to linked users (web `send_broadcast_alert`):
    /// (queued, skipped). Sends run on a task owned by the app context.
    pub fn broadcast(
        &self,
        ctx: &Arc<AppState>,
        message: &str,
        broker: Option<String>,
        notif: Option<bool>,
    ) -> (usize, usize) {
        let users = ctx
            .sqlite
            .conn()
            .and_then(|c| db::all_users(&c, broker.as_deref(), notif))
            .unwrap_or_default();
        let mut targets = Vec::new();
        let mut skipped = 0;
        for u in users {
            if u.notifications_enabled {
                targets.push(u.whatsapp_jid);
            } else {
                skipped += 1;
            }
        }
        let queued = targets.len();
        let weak = Arc::downgrade(ctx);
        let msg = message.to_string();
        ctx.spawn(async move {
            for t in targets {
                let Some(ctx) = weak.upgrade() else { return };
                ctx.messaging.whatsapp.send_alert(&ctx, &[t], &msg).await;
            }
        });
        (queued, skipped)
    }
}
