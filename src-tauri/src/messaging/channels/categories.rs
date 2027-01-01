//! The groups of order events a trader routes to each alert channel (web
//! `services/alerts/categories.py`).
//!
//! The /alerts page shows one row per group and one column per channel. A
//! group is the smallest thing a trader decides about: "tell me on Slack
//! when a GTT fires" is a sensible choice, "tell me about gtt.modified but
//! not gtt.placed" is not one anybody makes.
//!
//! Only events that report something that happened are here. Failures and
//! validation errors (`order.failed`, `analyzer.error`, the desktop's
//! `order.unconfirmed`) have never been sent to Telegram or WhatsApp,
//! because a script retrying a bad order turns every chat into a stream of
//! rejections. They stay off every channel.
//!
//! [`NEEDS_YOU`] is not about an order that was placed: a bot's order waits
//! for the trader's approval, a bot asks something, or could not start. It
//! says what an order nobody has approved would do, so a channel carries it
//! only once the trader ticks it ([`on_by_default`]); the web sends it to
//! every channel nobody has changed.
//!
//! Two alerts are not groups at all. WhatsApp logging OpenAlgo's linked
//! device out ([`ALERTS_STOPPED`], web #2781) goes to every channel that is
//! switched on, whatever groups it has, as nobody would choose not to hear
//! that their alerts stopped. A scalping stop or Close that did not close
//! its position ([`STOP_EXIT`], web #2909) goes to every channel that
//! receives any group.

use crate::events::Topic;

/// One group of order events, as the /alerts page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Category {
    /// Stable identifier stored with each channel's settings.
    pub id: &'static str,
    /// What the trader reads.
    pub label: &'static str,
    /// One sentence on what the group covers.
    pub description: &'static str,
    /// The event-bus topics that belong to the group.
    pub topics: &'static [Topic],
}

/// Every group, in the order the page shows them.
pub const CATEGORIES: &[Category] = &[
    Category {
        id: "orders_placed",
        label: "Orders placed",
        description: "New orders, and smart orders that found nothing to change.",
        topics: &[Topic::OrderPlaced, Topic::OrderNoAction],
    },
    Category {
        id: "orders_modified",
        label: "Orders modified",
        description: "A change to the price or quantity of an open order.",
        topics: &[Topic::OrderModified],
    },
    Category {
        id: "orders_cancelled",
        label: "Orders cancelled",
        description: "One order cancelled, or every open order cancelled at once.",
        topics: &[Topic::OrderCancelled, Topic::AllOrdersCancelled],
    },
    Category {
        id: "positions_closed",
        label: "Positions closed",
        description: "One position or every open position squared off.",
        topics: &[Topic::PositionClosed],
    },
    Category {
        id: "batch_orders",
        label: "Basket, split and options orders",
        description: "Orders sent together, with how many went through.",
        topics: &[
            Topic::BasketCompleted,
            Topic::SplitCompleted,
            Topic::OptionsCompleted,
            Topic::MultiOrderCompleted,
        ],
    },
    Category {
        id: "gtt_orders",
        label: "GTT orders",
        description: "GTT orders placed, modified, cancelled, triggered or expired.",
        topics: &[
            Topic::GttPlaced,
            Topic::GttModified,
            Topic::GttCancelled,
            Topic::GttTriggered,
            Topic::GttExpired,
        ],
    },
    Category {
        id: NEEDS_YOU,
        label: "Needs you",
        description: "A bot's order or change waiting on your approval, a question it asked, and \
            a check-back or watch that could not run.",
        topics: &[Topic::AgentNeedsYou],
    },
];

/// Something in the Agent's Inbox that waits on the trader.
pub const NEEDS_YOU: &str = "needs_you";

/// WhatsApp logged OpenAlgo out: not a group the /alerts page shows.
pub const ALERTS_STOPPED: &str = "alerts_stopped";

/// A scalping stop or Close that needs the trader, or no longer does: not a
/// group the /alerts page shows.
pub const STOP_EXIT: &str = "stop_exit";

/// Alerts every channel that is on receives, whatever its groups.
pub const ALWAYS_SENT: &[&str] = &[ALERTS_STOPPED];

/// Whether `id` names a group.
pub fn is_known(id: &str) -> bool {
    CATEGORIES.iter().any(|c| c.id == id)
}

/// The group a topic belongs to, [`ALERTS_STOPPED`] or [`STOP_EXIT`]. A
/// topic in none raises no alert.
pub fn category_of(topic: Topic) -> Option<&'static str> {
    match topic {
        Topic::WhatsAppLoggedOut => Some(ALERTS_STOPPED),
        Topic::ScalpingStopExit => Some(STOP_EXIT),
        _ => CATEGORIES
            .iter()
            .find(|c| c.topics.contains(&topic))
            .map(|c| c.id),
    }
}

/// The topics that raise an alert, for the subscribers to register: the
/// order topics, and the two alerts that are not groups.
pub fn alert_topics() -> Vec<Topic> {
    CATEGORIES
        .iter()
        .flat_map(|c| c.topics.iter().copied())
        .chain([Topic::WhatsAppLoggedOut, Topic::ScalpingStopExit])
        .collect()
}

/// Every group id, in page order.
pub fn all_ids() -> impl Iterator<Item = &'static str> {
    CATEGORIES.iter().map(|c| c.id)
}

/// The groups a channel carries before anybody changes it.
pub fn on_by_default() -> impl Iterator<Item = &'static str> {
    all_ids().filter(|id| *id != NEEDS_YOU)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Web test/test_alerts_routing.py::test_the_same_topics_raise_an_alert_as_before
    #[test]
    fn the_same_topics_raise_an_alert_as_before() {
        let previously: BTreeSet<&str> = [
            "order.placed",
            "order.no_action",
            "order.modified",
            "order.cancelled",
            "orders.all_cancelled",
            "position.closed",
            "basket.completed",
            "split.completed",
            "options.completed",
            "multiorder.completed",
            "gtt.placed",
            "gtt.modified",
            "gtt.cancelled",
            "gtt.triggered",
            "gtt.expired",
            "agent.needs_you",
            "whatsapp.logged_out",
            "scalping.stop_exit",
        ]
        .into_iter()
        .collect();
        let now: BTreeSet<&str> = alert_topics().iter().map(Topic::as_str).collect();
        assert_eq!(now, previously);
        assert_eq!(alert_topics().len(), previously.len(), "no topic twice");
    }

    /// Web test/test_whatsapp_logout_notice.py::test_it_is_not_a_group_a_trader_can_untick
    #[test]
    fn a_whatsapp_logout_is_not_a_group_a_trader_can_untick() {
        assert!(!is_known(ALERTS_STOPPED));
        assert!(!all_ids().any(|id| id == ALERTS_STOPPED));
        assert_eq!(category_of(Topic::WhatsAppLoggedOut), Some(ALERTS_STOPPED));
    }

    /// Web test/test_alerts_routing.py: a stop's exit is not on the page.
    #[test]
    fn a_stops_exit_is_not_a_group_on_the_page() {
        assert!(!is_known(STOP_EXIT));
        assert_eq!(category_of(Topic::ScalpingStopExit), Some(STOP_EXIT));
    }

    /// Web test/test_alerts_routing.py::test_failures_and_engine_events_raise_no_alert
    #[test]
    fn failures_and_engine_events_raise_no_alert() {
        for topic in [
            Topic::OrderFailed,
            Topic::OrderModifyFailed,
            Topic::OrderCancelFailed,
            Topic::AnalyzerError,
            Topic::GttFailed,
            Topic::OrderUpdate,
            Topic::SandboxOrderFilled,
            Topic::OrderUnconfirmed,
        ] {
            assert_eq!(category_of(topic), None, "{}", topic.as_str());
        }
    }

    /// Web test/test_alerts_routing.py::test_each_alerting_topic_has_its_group
    #[test]
    fn each_alerting_topic_has_its_group() {
        for (topic, group) in [
            (Topic::OrderPlaced, "orders_placed"),
            (Topic::OrderNoAction, "orders_placed"),
            (Topic::OrderModified, "orders_modified"),
            (Topic::OrderCancelled, "orders_cancelled"),
            (Topic::AllOrdersCancelled, "orders_cancelled"),
            (Topic::PositionClosed, "positions_closed"),
            (Topic::BasketCompleted, "batch_orders"),
            (Topic::SplitCompleted, "batch_orders"),
            (Topic::OptionsCompleted, "batch_orders"),
            (Topic::MultiOrderCompleted, "batch_orders"),
            (Topic::GttTriggered, "gtt_orders"),
            (Topic::AgentNeedsYou, "needs_you"),
        ] {
            assert_eq!(category_of(topic), Some(group), "{}", topic.as_str());
        }
        assert_eq!(
            all_ids().collect::<Vec<_>>(),
            [
                "orders_placed",
                "orders_modified",
                "orders_cancelled",
                "positions_closed",
                "batch_orders",
                "gtt_orders",
                "needs_you"
            ]
        );
    }
}
