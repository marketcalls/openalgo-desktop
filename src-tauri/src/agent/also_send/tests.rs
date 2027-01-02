//! Web test/test_agent_report_delivery.py: what may be chosen, what leaves,
//! and what a channel that cannot carry it says.

use super::deliver::{deliver, Asks, Keeper, Lanes, Outgoing, DELIVERED, QUEUE_LIMIT};
use super::*;
use crate::events::bus::Lane;
use crate::events::{Event, NeedsYou, Subscriber, Topic};
use crate::flow::contract::env::{HttpCall, HttpReply, OutboundHttp};
use crate::messaging::channels::settings::{save_webhook, update, Change};
use crate::messaging::channels::testkit::{url, with_provider, Provider, SLACK_URL};
use crate::messaging::channels::webhook::WebhookKind;
use crate::security::Secret;
use crate::state::testing::TestCtx;
use crate::state::BrokerSession;
use async_trait::async_trait;
use parking_lot::Mutex;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

fn to(names: &[&str]) -> SendTo {
    SendTo::of(names.iter().filter_map(|n| ChannelName::parse(n)))
}

type Chosen = std::result::Result<Vec<&'static str>, String>;

fn chosen(t: &TestCtx, raw: Value, stored: &[&str]) -> Chosen {
    let chosen = SendTo::chosen(&t.ctx, &raw, &to(stored)).unwrap();
    chosen.map(|to| to.names())
}

#[tokio::test]
async fn a_channel_is_chosen_by_name_once_it_is_set_up() {
    let (t, _) = with_provider();
    let choose = |raw: Value| chosen(&t, raw, &[]);
    assert_eq!(choose(json!([])), Ok(vec![]));
    assert_eq!(choose(Value::Null), Ok(vec![]));
    for wrong in [json!("slack"), json!({"slack": true}), json!([1])] {
        let said = Err("send_to must be a list of channel names.".to_string());
        assert_eq!(choose(wrong), said);
    }
    assert_eq!(
        choose(json!(["slack", "fax", "sms"])).unwrap_err(),
        "Unknown channel: fax, sms. Choose from telegram, whatsapp, slack, discord."
    );
    assert_eq!(
        choose(json!(["slack"])).unwrap_err(),
        "Slack is not set up. Set it up on the Alerts page first, then choose it here."
    );
    assert_eq!(
        choose(json!(["discord", "slack"])).unwrap_err(),
        "Slack and Discord are not set up. Set them up on the Alerts page first, then choose them here."
    );
    assert!(set_up(&t.ctx).unwrap().is_empty());
    save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    assert_eq!(set_up(&t.ctx).unwrap(), ["slack"]);
    assert_eq!(choose(json!(["slack", "slack"])), Ok(vec!["slack"]));
    // One chosen before may stay when it stops being set up.
    let kept = chosen(&t, json!(["discord", "slack"]), &["discord"]);
    assert_eq!(kept, Ok(vec!["slack", "discord"]));
}

#[test]
fn a_choice_is_kept_and_sent_as_the_web_has_it() {
    let set_with = SetWith {
        trading_enabled: true,
        web_search: false,
        to: to(&["discord", "telegram"]),
    };
    let stored = set_with.stored().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stored).unwrap(),
        json!({
            "trading_enabled": true, "web_search": false,
            "send_to": ["telegram", "discord"], "send_places": {"discord": "webhook"},
        })
    );
    assert_eq!(SetWith::read(&stored), set_with);
    // A row of the web's, and one that is damaged: no order tools.
    assert_eq!(SetWith::read("{}"), SetWith::default());
    assert_eq!(SetWith::read("trading"), SetWith::default());
    for (names, said) in [
        (&[][..], ""),
        (&["slack"], "Slack"),
        (&["slack", "telegram"], "Telegram and Slack"),
        (
            &["slack", "telegram", "whatsapp"],
            "Telegram, WhatsApp and Slack",
        ),
    ] {
        assert_eq!(to(names).labels(), said);
    }
}

/// How the channels took the answers.
static SENT: Mutex<Vec<(i64, ChannelName, String)>> = Mutex::new(Vec::new());

struct Told;

#[async_trait]
impl Keeper for Told {
    async fn sent(&self, _: &Arc<AppState>, row: i64, channel: ChannelName, outcome: &str) {
        SENT.lock().push((row, channel, outcome.to_string()));
    }
}

fn outcome_of(row: i64) -> Option<String> {
    let sent = SENT.lock();
    let mut of_row = sent.iter().filter(|s| s.0 == row);
    let outcome = of_row.next().map(|s| s.2.clone());
    assert!(of_row.next().is_none(), "told once");
    outcome
}

async fn wait_for(row: i64) -> String {
    for _ in 0..1000 {
        if let Some(outcome) = outcome_of(row) {
            return outcome;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nothing was told of answer {}", row)
}

fn sign_in(t: &TestCtx) {
    let s = t.ctx.sessions.create(t.ctx.now());
    t.ctx
        .sessions
        .update(&s.id, |x| x.user = Some("trader".into()));
}

/// A signed-in trader whose Slack is set up.
fn with_slack() -> (TestCtx, Arc<Provider>) {
    let (t, provider) = with_provider();
    save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    sign_in(&t);
    (t, provider)
}

fn answer(row: i64, text: &str) -> Outgoing {
    Outgoing {
        heading: "Look at SBIN".into(),
        text: text.into(),
        to: to(&["slack"]),
        keeper: &Told,
        row,
        question: None,
    }
}

fn connected(account: &str) -> BrokerSession {
    BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: Secret::new("token"),
        feed_token: None,
        user_id: account.into(),
        user_name: None,
        authenticated_at: chrono::Utc::now(),
    }
}

/// No key and no account of the broker's leaves, wherever the cut falls.
#[tokio::test]
async fn an_answer_leaves_without_keys_and_without_the_account() {
    let (t, provider) = with_slack();
    t.ctx.set_broker_session(Some(connected("AB1234")));
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let text = format!("**SBIN** is at 812.50 in ab1234, with {key}.");
    let mut out = answer(1, &text);
    out.heading = "Look at SBIN in AB1234".into();
    deliver(&t.ctx, out).await;
    assert_eq!(wait_for(1).await, DELIVERED);
    let sent = provider.text(0);
    assert!(sent.starts_with("Look at SBIN in"), "{}", sent);
    assert!(sent.contains("*SBIN* is at 812.50"), "{}", sent);
    assert!(!sent.to_lowercase().contains("ab1234"), "{}", sent);
    assert!(!sent.contains(&key), "{}", sent);
    // The part of a key that fits before the cut is masked too.
    let long = format!("{} {}", "word ".repeat(750), key);
    deliver(&t.ctx, answer(2, &long)).await;
    assert_eq!(wait_for(2).await, DELIVERED);
    assert!(!provider.text(1).contains("sk-abc"));
}

fn switch_slack(t: &TestCtx, on: bool) {
    let change = Change {
        enabled: Some(on),
        ..Default::default()
    };
    update(&t.ctx, ChannelName::Slack, change).unwrap();
}

#[tokio::test]
async fn a_channel_that_carries_nothing_says_what_to_do() {
    let (t, provider) = with_slack();
    switch_slack(&t, false);
    deliver(&t.ctx, answer(10, "Done.")).await;
    assert_eq!(
        wait_for(10).await,
        "Slack alerts are turned off on the Alerts page."
    );
    let mut out = answer(11, "Done.");
    out.to = to(&["telegram"]);
    deliver(&t.ctx, out).await;
    assert_eq!(
        wait_for(11).await,
        "Telegram is not set up. Set it up on its page in OpenAlgo, or untick it here."
    );
    switch_slack(&t, true);
    *provider.status.lock() = 404;
    deliver(&t.ctx, answer(12, "Done.")).await;
    let said = wait_for(12).await;
    assert!(
        said != DELIVERED && !said.contains("hooks.slack"),
        "{}",
        said
    );
}

/// A provider that answers once it is told to.
#[derive(Default)]
struct Slow {
    asked: Mutex<Vec<String>>,
    go_on: Notify,
}

#[async_trait]
impl OutboundHttp for Slow {
    async fn resolve(&self, _: &str) -> std::result::Result<Vec<IpAddr>, String> {
        Ok(vec!["104.18.0.10".parse().unwrap()])
    }
    async fn send(&self, call: HttpCall) -> std::result::Result<HttpReply, String> {
        let body = String::from_utf8(call.body.unwrap()).unwrap();
        self.asked.lock().push(body);
        self.go_on.notified().await;
        Ok(HttpReply {
            status: 200,
            headers: Vec::new(),
            body: b"ok".to_vec(),
        })
    }
}

/// One at a time and in their order; one too many is refused and says so; and
/// what still waits at the sign-out stays in OpenAlgo.
#[tokio::test]
async fn answers_wait_for_each_other_and_none_leaves_after_the_sign_out() {
    let (t, _) = with_slack();
    let slow = Arc::new(Slow::default());
    t.ctx.messaging.channels.http.set(slow.clone());
    let most = QUEUE_LIMIT as i64;
    for n in 0..=most {
        deliver(&t.ctx, answer(100 + n, &format!("Answer {n}."))).await;
    }
    assert_eq!(
        wait_for(100 + most).await,
        "Too many answers are waiting for Slack, so this one was not sent."
    );
    slow.go_on.notify_one();
    assert_eq!(wait_for(100).await, DELIVERED);
    while slow.asked.lock().len() < 2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    t.ctx.sessions.clear();
    sign_in(&t);
    slow.go_on.notify_one();
    assert_eq!(wait_for(101).await, DELIVERED, "it was on its way");
    for n in 2..most {
        let said = wait_for(100 + n).await;
        assert_eq!(said, "You signed out before this was sent.", "{}", n);
    }
    let asked = slow.asked.lock().clone();
    assert_eq!(asked.len(), 2);
    for (n, body) in asked.iter().enumerate() {
        assert!(body.contains(&format!("Answer {n}.")), "{}", body);
    }
}

/// The queues are the app's.
#[tokio::test]
async fn a_channel_has_one_queue() {
    let (t, _) = with_provider();
    let lanes = Lanes::default();
    let first = lanes.of(&t.ctx, ChannelName::Slack);
    assert!(Arc::ptr_eq(&first, &lanes.of(&t.ctx, ChannelName::Slack)));
    assert!(!Arc::ptr_eq(
        &first,
        &lanes.of(&t.ctx, ChannelName::Discord)
    ));
    assert_eq!(first.capacity(), QUEUE_LIMIT);
}

/// The alerts of what waits on the trader.
#[derive(Default)]
struct Alerts(Mutex<Vec<NeedsYou>>);

#[async_trait]
impl Subscriber for Alerts {
    fn name(&self) -> &'static str {
        "alerts"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![Topic::AgentNeedsYou]
    }
    async fn handle(&self, event: Arc<Event>) {
        if let Event::AgentNeedsYou(alert) = event.as_ref() {
            self.0.lock().push(alert.clone());
        }
    }
}

fn asks(row: i64, question: &str) -> Outgoing {
    let mut out = answer(row, &format!("NIFTY broke out. Question: {question}"));
    out.question = Some(Asks {
        item: format!("run-{row}"),
        bot: None,
        subject: "Gap scan".into(),
        question: question.into(),
    });
    out
}

/// A question is masked when its report is: the account it names may be
/// another one's by the time its channel has not taken it.
#[tokio::test]
async fn an_alert_names_no_account_that_was_connected_when_it_was_asked() {
    let (t, provider) = with_slack();
    let alerts = Arc::new(Alerts::default());
    t.ctx.bus.subscribe(alerts.clone(), Lane::BestEffort);
    let slow = Arc::new(Slow::default());
    t.ctx.messaging.channels.http.set(slow.clone());
    t.ctx.set_broker_session(Some(connected("AB1234")));
    deliver(&t.ctx, answer(40, "First.")).await;
    while slow.asked.lock().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    deliver(&t.ctx, asks(41, "Buy it in AB1234?")).await;
    t.ctx.set_broker_session(Some(connected("CD5678")));
    *provider.status.lock() = 404;
    t.ctx.messaging.channels.http.set(provider);
    slow.go_on.notify_one();
    assert_ne!(wait_for(41).await, DELIVERED);
    while alerts.0.lock().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let text = alerts.0.lock()[0].text.clone();
    assert!(text.starts_with("Buy it in"), "{}", text);
    assert!(!text.contains("AB1234"), "{}", text);
}

/// The web's `test_a_question_that_did_not_reach_a_channel_pings_it_as_needs_you`.
/// Here the alert goes to that channel alone: every other one has the report,
/// or the alert of the question's own item.
#[tokio::test]
async fn a_question_its_channel_did_not_take_is_alerted_there() {
    let (t, provider) = with_slack();
    let alerts = Arc::new(Alerts::default());
    t.ctx.bus.subscribe(alerts.clone(), Lane::BestEffort);
    let asks = |row: i64| asks(row, "Buy it?");
    deliver(&t.ctx, asks(30)).await;
    assert_eq!(wait_for(30).await, DELIVERED);
    *provider.status.lock() = 404;
    deliver(&t.ctx, answer(31, "Nothing new.")).await;
    assert_ne!(wait_for(31).await, DELIVERED);
    deliver(&t.ctx, asks(32)).await;
    assert_ne!(wait_for(32).await, DELIVERED);
    while alerts.0.lock().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Nobody is told of it once nobody is signed in.
    t.ctx.sessions.clear();
    deliver(&t.ctx, asks(33)).await;
    assert_eq!(wait_for(33).await, "You signed out before this was sent.");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let told = alerts.0.lock().clone();
    assert_eq!(told.len(), 1, "{:?}", told);
    let alert = &told[0];
    assert_eq!((alert.kind, alert.origin), ("question", "routine"));
    assert_eq!((&*alert.subject, &*alert.text), ("Gap scan", "Buy it?"));
    let others = [
        ChannelName::Telegram,
        ChannelName::WhatsApp,
        ChannelName::Discord,
    ];
    assert_eq!(alert.skip, others);
}
