//! A scalping stop or Close that needs the trader, or no longer does, on the
//! alert channels (web `StopExitEvent`, `services/alerts/formatting.py`
//! `stop_exit_message`): the trader may be away from the browser with a
//! position that nothing protects.
//!
//! It is not a group of the /alerts page (`categories::STOP_EXIT`): every
//! channel that is on and receives any group of orders is told. On WhatsApp
//! it waits for the device to connect (`whatsapp::stop_notices`).

use super::formatting::{AlertMessage, ANALYZE_BANNER};
use super::{webhook, ChannelName};
use crate::events::StopNotice;
use crate::messaging::alerts;
use crate::scalping::store::MODE_LIVE;
use crate::state::AppState;
use std::sync::Arc;

/// The alert, channel-neutral. A notice about every stop names no contract.
fn message(notice: &StopNotice, time: &str) -> AlertMessage {
    let mut lines = Vec::new();
    if !notice.symbol.is_empty() {
        lines.push(format!("Symbol: {}", notice.symbol));
        lines.push(format!("Exchange: {}", notice.exchange));
        lines.push(format!("Product: {}", notice.product));
        if notice.mode != MODE_LIVE {
            lines.push(format!("Mode: {}", ANALYZE_BANNER));
        }
    }
    lines.push(notice.text.clone());
    lines.push(format!("Time: {}", time));
    AlertMessage {
        title: if notice.needs_trader {
            "Stop Needs You"
        } else {
            "Stop No Longer Needs You"
        },
        lines,
        banner: None,
        strategy: None,
    }
}

/// Hand the notice to `channel`, which receives it.
pub async fn deliver(ctx: &Arc<AppState>, channel: ChannelName, notice: &StopNotice) {
    let alert = message(notice, &alerts::local_time(ctx));
    match channel {
        ChannelName::Telegram => ctx.messaging.telegram.send_notice(ctx, &alert).await,
        ChannelName::WhatsApp => ctx.messaging.whatsapp.send_stop_notice(ctx, &alert),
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

    fn notice(mode: &str, needs_trader: bool) -> StopNotice {
        StopNotice {
            mode: mode.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            text: "The position is still open.".into(),
            needs_trader,
        }
    }

    /// Web test/test_scalping_stop_alerts.py, the alert's words.
    #[test]
    fn the_alert_names_the_contract_the_mode_and_what_to_do() {
        let live = message(&notice("live", true), "09:20:00");
        assert_eq!(live.title, "Stop Needs You");
        assert_eq!(
            live.lines,
            [
                "Symbol: SBIN",
                "Exchange: NSE",
                "Product: MIS",
                "The position is still open.",
                "Time: 09:20:00"
            ]
        );
        let sandbox = message(&notice("analyze", false), "09:20:00");
        assert_eq!(sandbox.title, "Stop No Longer Needs You");
        assert_eq!(sandbox.lines[3], "Mode: ANALYZE MODE - No Real Order");
        let every = StopNotice {
            text: "All of them.".into(),
            needs_trader: true,
            ..StopNotice::default()
        };
        assert_eq!(
            message(&every, "09:20:00").lines,
            ["All of them.", "Time: 09:20:00"]
        );
    }
}
