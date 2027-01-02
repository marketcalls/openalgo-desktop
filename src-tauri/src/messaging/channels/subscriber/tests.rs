//! Order events reach the channels routed to them, on the app's real bus
//! (web `test/test_alerts_routing.py`, "On a real event bus").

use super::*;
use crate::events::{GttKind, Mode, OrderMeta};
use crate::messaging::channels::settings::{self, Change};
use crate::messaging::channels::testkit::{url, with_provider, DISCORD_URL, SLACK_URL};
use crate::messaging::channels::webhook::WebhookKind;
use crate::messaging::whatsapp::testkit::Phone;
use crate::state::testing::TestCtx;
use serde_json::json;
use std::time::Duration;

fn meta(api_type: &str, request: serde_json::Value, response: serde_json::Value) -> OrderMeta {
    OrderMeta {
        mode: Mode::Live,
        api_type: api_type.into(),
        request_data: request,
        response_data: response,
    }
}

fn placed() -> Event {
    Event::OrderPlaced {
        meta: meta(
            "placeorder",
            json!({"symbol": "SBIN", "action": "BUY", "quantity": "1"}),
            json!({"status": "success", "orderid": "1"}),
        ),
        strategy: String::new(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        quantity: 1.into(),
        pricetype: "MARKET".into(),
        product: "MIS".into(),
        orderid: "1".into(),
    }
}

fn failed() -> Event {
    Event::OrderFailed {
        meta: meta(
            "placeorder",
            json!({"symbol": "SBIN"}),
            json!({"status": "error", "message": "Rejected"}),
        ),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        error_message: "Rejected".into(),
    }
}

fn gtt_triggered() -> Event {
    let order = crate::events::TriggeredOrder {
        orderid: "77".into(),
        strategy: "GTT".into(),
        product: "CNC".into(),
    };
    crate::sandbox::events::gtt_triggered("G1", "SBIN", "NSE", "", &[790.0], order)
}

async fn wait_for(count: impl Fn() -> usize, n: usize) {
    for _ in 0..500 {
        if count() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("waited for {} posts, saw {}", n, count());
}

/// Web test/test_alerts_routing.py::test_an_order_event_costs_the_bus_two_alert_callbacks,
/// in the desktop's form: one subscriber per channel, each on the alert
/// topics only.
#[tokio::test]
async fn every_channel_is_its_own_subscriber() {
    let (t, _) = with_provider();
    let names: Vec<&str> = t.ctx.bus.queue_depths().iter().map(|q| q.name).collect();
    for channel in ChannelName::ALL {
        assert_eq!(
            names.iter().filter(|n| **n == channel.name()).count(),
            1,
            "{}",
            channel.name()
        );
    }
    let alerts = ChannelAlerts::new(std::sync::Weak::new(), ChannelName::Slack);
    assert_eq!(alerts.topics(), categories::alert_topics());
}

/// Web test/test_alerts_routing.py::test_one_order_event_reaches_every_channel_exactly_once
/// and ::test_a_failure_event_reaches_no_channel
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_event_reaches_each_channel_once_and_a_failure_none() {
    let (t, p) = with_provider();
    *p.status.lock() = 204;
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Discord, DISCORD_URL)).unwrap();
    t.ctx.bus.publish(failed());
    t.ctx.bus.publish(placed());
    wait_for(|| p.count(), 2).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(p.count(), 2, "one post per channel");
    let mut hosts: Vec<String> = (0..2).map(|i| p.url(i)).collect();
    hosts.sort();
    assert!(hosts[0].starts_with("https://discord.com/"));
    assert!(hosts[1].starts_with("https://hooks.slack.com/"));
    for i in 0..2 {
        assert!(p.text(i).contains("Order Placed"), "{}", p.text(i));
    }
}

/// Web test/test_alerts_routing.py::test_a_group_routed_away_from_a_channel_is_not_handed_to_it
/// and ::test_no_alert_is_published_when_no_channel_wants_it
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_groups_routed_to_a_channel_reach_it() {
    let (t, p) = with_provider();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::update(
        &t.ctx,
        ChannelName::Slack,
        Change {
            enabled: None,
            categories: Some(vec!["gtt_orders".into()]),
        },
    )
    .unwrap();
    t.ctx.bus.publish(placed());
    t.ctx.bus.publish(gtt_triggered());
    wait_for(|| p.count(), 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(p.count(), 1);
    let text = p.text(0);
    assert!(text.starts_with("*GTT Triggered*"), "{}", text);
    assert!(text.contains("Trigger Prices: 790.0") && text.contains("Order ID: 77"));
    // Discord was never set up: nothing reached it.
    assert!(p.url(0).starts_with("https://hooks.slack.com/"));
}

/// Web test/test_alerts_routing.py::test_a_failing_channel_does_not_stop_the_others:
/// Slack's saved webhook can no longer be opened; Discord still posts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_channel_does_not_stop_the_others() {
    let (t, p) = with_provider();
    *p.status.lock() = 204;
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Discord, DISCORD_URL)).unwrap();
    t.ctx
        .sqlite
        .conn()
        .unwrap()
        .execute(
            "UPDATE alert_channels SET webhook_url = 'not-a-ciphertext' WHERE channel = 'slack'",
            [],
        )
        .unwrap();
    t.ctx.bus.publish(Event::Gtt {
        kind: GttKind::Placed,
        meta: meta(
            "placegttorder",
            json!({"symbol": "SBIN", "trigger_type": "SINGLE", "triggerprice_tg": 850.0}),
            json!({"status": "success", "trigger_id": "G9"}),
        ),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        trigger_id: "G9".into(),
        triggered: None,
    });
    wait_for(|| p.count(), 1).await;
    assert!(p.url(0).starts_with("https://discord.com/"));
    assert!(p.text(0).contains("Trigger ID: G9"));
}

/// Web test/test_whatsapp_logout_notice.py::test_every_other_channel_that_is_on_is_handed_it_and_whatsapp_never:
/// Slack is on with no group ticked and still gets it; Discord is switched
/// off and does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_whatsapp_logout_reaches_every_channel_that_is_on_whatever_its_groups() {
    let (t, p) = with_provider();
    *p.status.lock() = 204;
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Discord, DISCORD_URL)).unwrap();
    settings::update(
        &t.ctx,
        ChannelName::Slack,
        Change {
            enabled: None,
            categories: Some(Vec::new()),
        },
    )
    .unwrap();
    settings::update(
        &t.ctx,
        ChannelName::Discord,
        Change {
            enabled: Some(false),
            categories: None,
        },
    )
    .unwrap();
    t.ctx.bus.publish(placed());
    t.ctx.bus.publish(Event::WhatsAppLoggedOut {
        link: "https://algo.example.com/whatsapp".into(),
    });
    wait_for(|| p.count(), 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(p.count(), 1, "the logout only, on Slack only");
    assert!(p.url(0).starts_with("https://hooks.slack.com/"));
    let text = p.text(0);
    assert!(text.starts_with("*WhatsApp Logged Out*\n"), "{}", text);
    assert!(
        text.contains("Pair it again: https://algo.example.com/whatsapp"),
        "{}",
        text
    );
    assert!(!text.contains("LIVE MODE"), "{}", text);
}

/// Web test/test_scalping_stop_alerts.py: the trader is told of a stop that
/// did not close its position with no page open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_that_needs_the_trader_reaches_a_channel_with_any_group() {
    let (t, p) = with_provider();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::update(
        &t.ctx,
        ChannelName::Slack,
        Change {
            enabled: None,
            categories: Some(vec!["gtt_orders".into()]),
        },
    )
    .unwrap();
    let notice = |text: &str, needs_trader| {
        Event::ScalpingStop(crate::events::StopNotice {
            mode: "live".into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            text: text.into(),
            needs_trader,
        })
    };
    // A position closed with nobody told of a problem: nothing is sent.
    t.ctx.bus.publish(notice("", false));
    t.ctx
        .bus
        .publish(notice("The broker refused its exit: No margin.", true));
    wait_for(|| p.count(), 1).await;
    let text = p.text(0);
    assert!(text.starts_with("*Stop Needs You*"), "{}", text);
    assert!(text.contains("Symbol: SBIN"), "{}", text);
    assert!(text.contains("refused its exit: No margin."), "{}", text);
}

/// What waits on the trader goes to the channels they ticked "Needs you" for
/// and to no other: it says what an order nobody has approved would do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_on_the_trader_goes_only_where_they_ticked_it() {
    let (t, p) = with_provider();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    settings::save_webhook(&t.ctx, &url(WebhookKind::Discord, DISCORD_URL)).unwrap();
    settings::update(
        &t.ctx,
        ChannelName::Slack,
        Change {
            enabled: None,
            categories: Some(vec!["needs_you".into()]),
        },
    )
    .unwrap();
    t.ctx
        .bus
        .publish(Event::AgentNeedsYou(crate::events::NeedsYou {
            bot: "Scout".into(),
            kind: "approval",
            origin: "watch",
            subject: "SBIN is at 800.00".into(),
            text: "Buy 10 SBIN on NSE at market (MIS).".into(),
            skip: Vec::new(),
        }));
    wait_for(|| p.count(), 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(p.count(), 1, "on Slack only");
    assert!(p.url(0).starts_with("https://hooks.slack.com/"));
    let text = p.text(0);
    assert!(text.starts_with("*Bot Waits On Your Approval*"), "{}", text);
    assert!(text.contains("Details: Buy 10 SBIN on NSE"), "{}", text);
}

/// The web's `test_a_channel_that_carries_the_routines_report_is_not_pinged_again`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_that_has_the_question_already_gets_no_alert_of_it() {
    let (t, p) = with_provider();
    for (kind, channel, address) in [
        (WebhookKind::Slack, ChannelName::Slack, SLACK_URL),
        (WebhookKind::Discord, ChannelName::Discord, DISCORD_URL),
    ] {
        settings::save_webhook(&t.ctx, &url(kind, address)).unwrap();
        let change = Change {
            enabled: None,
            categories: Some(vec!["needs_you".into()]),
        };
        settings::update(&t.ctx, channel, change).unwrap();
    }
    t.ctx
        .bus
        .publish(Event::AgentNeedsYou(crate::events::NeedsYou {
            kind: "question",
            origin: "routine",
            skip: vec![ChannelName::Slack],
            ..Default::default()
        }));
    wait_for(|| p.count(), 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(p.count(), 1, "on Discord only");
    assert!(p.url(0).contains("discord.com"), "{}", p.url(0));
}

/// The trader's device is paired, and played by the test.
fn paired_phone(t: &TestCtx) -> Arc<Phone> {
    use crate::services::auth_service::AuthService;
    AuthService::setup(&t.ctx, "trader", "trader@example.com", "Secret@123").unwrap();
    let paired = "INSERT OR IGNORE INTO whatsapp_config (id) VALUES (1);
        UPDATE whatsapp_config SET is_paired = 1, owner_username = 'trader' WHERE id = 1;";
    t.ctx.sqlite.conn().unwrap().execute_batch(paired).unwrap();
    let phone = Arc::new(Phone::default());
    *t.ctx.messaging.whatsapp.phone.write() = Some(phone.clone());
    phone
}

fn needs_trader(text: &str) -> Event {
    Event::ScalpingStop(crate::events::StopNotice {
        mode: "live".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        text: text.into(),
        needs_trader: true,
    })
}

/// Web test/test_scalping_stop_alerts.py::
/// test_a_notice_about_a_stop_waits_until_whatsapp_has_connected,
/// ::test_the_notices_that_wait_for_whatsapp_arrive_in_order and
/// ::test_an_order_alert_does_not_wait_for_whatsapp: after a restart a stop
/// that needs the trader is found before WhatsApp is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notice_about_a_stop_waits_for_whatsapp_and_an_order_alert_does_not() {
    let (t, _) = with_provider();
    let phone = paired_phone(&t);

    // An order alert finds nobody and is gone, as before.
    t.ctx.bus.publish(placed());
    wait_for(|| phone.asked(), 1).await;
    for text in ["first", "second", "third"] {
        t.ctx.bus.publish(needs_trader(text));
    }
    // Every notice was handled while WhatsApp was away.
    wait_for(|| phone.asked(), 2).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(phone.sent().is_empty());

    phone.connect();
    wait_for(|| phone.sent().len(), 3).await;
    t.ctx.bus.publish(placed());
    wait_for(|| phone.sent().len(), 4).await;
    let sent = phone.sent();
    for (message, text) in sent.iter().zip(["first", "second", "third"]) {
        assert!(message.starts_with("*Stop Needs You*\n"), "{message}");
        assert!(message.contains(&format!("\n{text}\n")), "{message}");
    }
    assert!(sent[3].starts_with("*Order Placed*\n"), "{}", sent[3]);
}

/// WhatsApp takes the login before it hands over what came while the device
/// was away, and until that is done a message is not sent and runs out of
/// time. A notice about a stop waits for the end of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notice_about_a_stop_waits_until_whatsapp_can_send() {
    let (t, _) = with_provider();
    let phone = paired_phone(&t);
    phone.log_in();
    t.ctx.bus.publish(needs_trader("first"));
    wait_for(|| phone.asked(), 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(phone.lost(), 0, "sent before WhatsApp could take it");

    phone.finish_sync();
    wait_for(|| phone.sent().len(), 1).await;
    assert!(phone.sent()[0].contains("\nfirst\n"), "{:?}", phone.sent());
}
