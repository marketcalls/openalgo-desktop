//! When WhatsApp logs OpenAlgo's linked device out, the trader is told
//! unasked, once per logout, on every other alert channel that is switched
//! on (web `services/whatsapp_logout_notice.py` and the `alerts_stopped`
//! routing, marketcalls/openalgo#2781).
//!
//! The /whatsapp page and every send already say so to whoever looks; an
//! unattended app has to say it unasked. The WhatsApp service publishes
//! [`Event::WhatsAppLoggedOut`] the first time a logout is seen since the
//! device was last paired or unlinked (`WhatsAppService::logged_out_by_whatsapp`).
//! Each channel's subscriber routes it like an order alert, except that it
//! is not a group (`categories::ALERTS_STOPPED`): every channel that is on
//! receives it, and WhatsApp itself is never asked to carry it. A channel
//! switched off on /alerts stays silent, and Telegram's own rules still
//! apply (bot started, the account linked with notifications on).
//!
//! The web also opens an item in the Agent's Inbox; the desktop's Agent
//! comes in a later version, so the alert channels are the whole notice.

use super::formatting::AlertMessage;
use super::{webhook, ChannelName};
use crate::config::ServerConfig;
use crate::events::Event;
use crate::messaging::alerts;
use crate::state::AppState;
use std::sync::Arc;

/// The alert's title (web `WHATSAPP_LOGGED_OUT_TITLE`).
pub const TITLE: &str = "WhatsApp Logged Out";

/// What stopped (web `logged_out_message`).
pub const STOPPED: &str = "WhatsApp logged out the linked device OpenAlgo sends from, so \
WhatsApp alerts and bot chats have stopped.";

/// Where the device is paired again.
pub const PAGE: &str = "/whatsapp";

/// The alert, channel-neutral: what stopped, where to pair again, and the
/// local time it was raised at.
pub fn message(link: &str, time: &str) -> AlertMessage {
    let pair_again = if link.is_empty() {
        "Pair it again on the WhatsApp page in OpenAlgo.".to_string()
    } else {
        format!("Pair it again: {}", link)
    };
    AlertMessage {
        title: TITLE,
        lines: vec![STOPPED.to_string(), pair_again, format!("Time: {}", time)],
        banner: None,
        strategy: None,
    }
}

/// The full address of the /whatsapp page (web `build_external_url`): the
/// Host Server URL while the tunnel is allowed, else this computer's own
/// address on the port the app listens on.
fn page_url(ctx: &AppState) -> String {
    page_url_for(ctx.server_config(), ctx.listening_port())
}

fn page_url_for(mut cfg: ServerConfig, listening_port: u16) -> String {
    cfg.http_port = listening_port;
    format!("{}{}", cfg.public_base_url(), PAGE)
}

/// Tell every other alert channel that is on: publish the logout.
pub fn publish(ctx: &AppState) {
    ctx.bus.publish(Event::WhatsAppLoggedOut {
        link: page_url(ctx),
    });
}

/// Hand the notice to `channel`, which the trader switched on. WhatsApp is
/// skipped: it is the channel that stopped.
pub async fn deliver(ctx: &Arc<AppState>, channel: ChannelName, link: &str) {
    let alert = message(link, &alerts::local_time(ctx));
    match channel.webhook() {
        Some(kind) => webhook::deliver_message(ctx, kind, &alert),
        None if channel == ChannelName::Telegram => {
            ctx.messaging.telegram.send_notice(ctx, &alert).await
        }
        None => tracing::debug!("WhatsApp is never told of its own logout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Web test/test_whatsapp_logout_notice.py::test_the_message_says_what_stopped_and_where_to_pair_again
    #[test]
    fn the_message_says_what_stopped_and_where_to_pair_again() {
        let m = message("https://algo.example.com/whatsapp", "09:15:00");
        assert_eq!(m.title, "WhatsApp Logged Out");
        assert_eq!(m.banner, None, "a logout is not an order: no mode banner");
        assert!(m.lines[0].contains("WhatsApp alerts"));
        assert_eq!(
            m.lines[1],
            "Pair it again: https://algo.example.com/whatsapp"
        );
        assert_eq!(m.lines[2], "Time: 09:15:00");
        assert_eq!(
            message("", "09:15:00").lines[1],
            "Pair it again on the WhatsApp page in OpenAlgo."
        );
    }

    /// A saved Host Server URL is linked only while the tunnel is allowed;
    /// otherwise the link is this computer's, on the port it listens on.
    /// The server build always links its domain: nginx serves it there
    /// and it has no tunnel switch (W5).
    #[test]
    fn the_link_is_the_host_server_only_while_the_tunnel_is_allowed() {
        let cfg = ServerConfig {
            http_port: 6100,
            host_server: Some("https://algo.example.com/".into()),
            ngrok_allow: false,
            ..ServerConfig::default()
        };
        assert_eq!(
            page_url_for(cfg.clone(), 5050),
            if crate::edition::SERVER {
                "https://algo.example.com/whatsapp"
            } else {
                "http://127.0.0.1:5050/whatsapp"
            }
        );
        let cfg = ServerConfig {
            ngrok_allow: true,
            ..cfg
        };
        assert_eq!(page_url_for(cfg, 5050), "https://algo.example.com/whatsapp");
    }

    /// Web test/test_whatsapp_logout_notice.py::test_telegram_sends_it_to_the_trader_while_the_bot_runs
    /// (the rendering part).
    #[test]
    fn telegram_reads_it_as_a_bold_title_and_escaped_lines() {
        let text = alerts::notice_text(&message("https://a.example.com/x_y/whatsapp", "09:15:00"));
        assert!(text.starts_with("*WhatsApp Logged Out*\n"), "{}", text);
        assert!(!text.contains("LIVE MODE"));
        assert!(
            text.contains("https://a.example.com/x\\_y/whatsapp"),
            "{}",
            text
        );
    }
}
