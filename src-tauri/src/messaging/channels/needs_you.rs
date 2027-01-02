//! Something waits on the trader while nobody looks: what the Agent's Inbox
//! opened for an answer OpenAlgo started itself, on the alert channels that
//! carry "Needs you" (web `NeedsYouEvent`, `services/alerts/formatting.py`
//! `report_message`).
//!
//! It says what an order waiting for approval would do, so it goes only
//! where the trader ticked that group (`categories::NEEDS_YOU`): no channel
//! carries it unasked. Its text has no key and no account in it by the time
//! it is published (`agent::leaving`).

use super::formatting::AlertMessage;
use super::{webhook, ChannelName};
use crate::events::NeedsYou;
use crate::messaging::alerts;
use crate::state::AppState;
use std::sync::Arc;

fn title(kind: &str) -> &'static str {
    match kind {
        "approval" => "Bot Waits On Your Approval",
        "question" => "Bot Asks You",
        "sign_in" => "Bot Needs A Sign-In",
        "failed" => "Bot Could Not Start",
        _ => "Needs You",
    }
}

fn from(origin: &str) -> &str {
    match origin {
        "check_back" => "Check-back",
        "routine" => "Automation",
        "watch" => "Watch",
        other => other,
    }
}

/// The alert, channel-neutral. It has no mode banner: it is not an order.
fn message(waits: &NeedsYou, time: &str) -> AlertMessage {
    let bot = if waits.bot.is_empty() {
        "A bot"
    } else {
        &waits.bot
    };
    let mut lines = vec![
        format!("Bot: {}", bot),
        format!("From: {}", from(waits.origin)),
    ];
    if !waits.subject.is_empty() {
        lines.push(format!("About: {}", waits.subject));
    }
    if !waits.text.is_empty() {
        let label = if waits.kind == "failed" {
            "Reason"
        } else {
            "Details"
        };
        lines.push(format!("{}: {}", label, waits.text));
    }
    lines.push("Open the Inbox in OpenAlgo.".into());
    lines.push(format!("Time: {}", time));
    AlertMessage {
        title: title(waits.kind),
        lines,
        banner: None,
        strategy: None,
    }
}

/// Hand the alert to `channel`, which the trader ticked "Needs you" for.
pub async fn deliver(ctx: &Arc<AppState>, channel: ChannelName, waits: &NeedsYou) {
    let alert = message(waits, &alerts::local_time(ctx));
    match channel {
        ChannelName::Telegram => ctx.messaging.telegram.send_notice(ctx, &alert).await,
        ChannelName::WhatsApp => ctx.messaging.whatsapp.send_notice(ctx, &alert),
        ChannelName::Slack | ChannelName::Discord => {
            if let Some(kind) = channel.webhook() {
                webhook::deliver_message(ctx, kind, &alert);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Web test/test_agent_needs_you_pings.py, the alert's words.
    #[test]
    fn the_alert_says_what_waits_and_where_to_answer() {
        let order = NeedsYou {
            bot: "Scout".into(),
            kind: "approval",
            origin: "watch",
            subject: "SBIN is at 800.00".into(),
            text: "Buy 10 SBIN on NSE at market (MIS).".into(),
            skip: Vec::new(),
        };
        let alert = message(&order, "09:20:00");
        assert_eq!(alert.title, "Bot Waits On Your Approval");
        assert_eq!(alert.banner, None, "it is not an order");
        assert_eq!(
            alert.lines,
            [
                "Bot: Scout",
                "From: Watch",
                "About: SBIN is at 800.00",
                "Details: Buy 10 SBIN on NSE at market (MIS).",
                "Open the Inbox in OpenAlgo.",
                "Time: 09:20:00"
            ]
        );
        let failed = NeedsYou {
            bot: String::new(),
            kind: "failed",
            origin: "check_back",
            subject: String::new(),
            text: "The broker is logged out.".into(),
            skip: Vec::new(),
        };
        let alert = message(&failed, "09:20:00");
        assert_eq!(alert.title, "Bot Could Not Start");
        assert_eq!(alert.lines[0], "Bot: A bot");
        assert_eq!(alert.lines[1], "From: Check-back");
        assert_eq!(alert.lines[2], "Reason: The broker is logged out.");
        // As the pages call it.
        assert_eq!(from("routine"), "Automation");
    }
}
