//! Sending an answer to the channels it was ticked for.
//!
//! Each channel has a queue of its own and sends one answer at a time, so a
//! channel that does not answer holds up no other, and two answers never
//! change places. What waits is bounded ([`QUEUE_LIMIT`]); one too many is
//! not sent, and its row says so. The queues are the app's and end with it.
//!
//! A question that ends an answer reaches each channel once: with the answer,
//! or, where that was not taken, as the "Needs you" alert the channels the
//! answer does not go to get.
//!
//! An answer goes out while the trader it was written for is signed in: what
//! still waits at a sign-out is not sent after it. Whether the channel is on,
//! and where it reaches, is read when it is sent, not when it was queued.

use super::layout::{laid_out, Answer};
use super::SendTo;
use crate::agent::chat_apps::questions::{self, Question};
use crate::agent::inbox;
use crate::agent::inbox::store::{Kind, NewItem};
use crate::agent::inbox::words::{one_line, PREVIEW_CHARS};
use crate::agent::leaving::masked;
use crate::agent::unattended::TurnOrigin;
use crate::messaging::channels::lane::Lane;
use crate::messaging::channels::webhook::post_to_saved;
use crate::messaging::channels::{settings, status, ChannelName};
use crate::messaging::telegram::TelegramService;
use crate::state::AppState;
use async_trait::async_trait;
use futures_util::FutureExt;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

/// Answers one channel may have waiting or being sent (the web's
/// `QUEUE_LIMIT`).
pub const QUEUE_LIMIT: usize = 20;

/// What a row keeps of a channel that took the answer.
pub const DELIVERED: &str = "delivered";

const SIGNED_OUT: &str = "You signed out before this was sent.";
const NO_TELEGRAM_ACCOUNT: &str =
    "No Telegram account with alerts on is linked to you. Send /link to the bot from Telegram.";
const BROKE: &str = "It could not be sent; OpenAlgo's log says why.";

/// Where a row keeps how each channel took its answer.
#[async_trait]
pub trait Keeper: Send + Sync {
    async fn sent(&self, app: &Arc<AppState>, row: i64, channel: ChannelName, outcome: &str);

    /// Whether the question of `row` is still on its way to its chat, and so to
    /// the Inbox.
    async fn question_comes(&self, _app: &Arc<AppState>, _row: i64) -> bool {
        false
    }
}

/// An answer on its way out.
pub struct Outgoing {
    /// What it is about, in one line.
    pub heading: String,
    pub text: String,
    pub to: SendTo,
    pub keeper: &'static dyn Keeper,
    /// The keeper's row.
    pub row: i64,
    /// What it asks the trader. Their next message in a chat app it went to
    /// answers it ([`questions`]).
    pub question: Option<Asks>,
}

/// A question to the trader at the end of an answer.
pub struct Asks {
    /// The name its item has in the Inbox (`request_id`).
    pub item: String,
    /// The bot that asks; none is the built-in one.
    pub bot: Option<i64>,
    /// The automation it is about.
    pub subject: String,
    pub question: String,
}

impl Asks {
    fn masked(self, mask: impl Fn(&str) -> String) -> Asks {
        Asks {
            subject: mask(&self.subject),
            question: mask(&self.question),
            ..self
        }
    }
}

/// Each channel's queue, made on first use.
#[derive(Default)]
pub struct Lanes(Mutex<HashMap<ChannelName, Arc<Lane>>>);

impl Lanes {
    pub(crate) fn of(&self, app: &Arc<AppState>, channel: ChannelName) -> Arc<Lane> {
        let mut lanes = self.0.lock();
        lanes
            .entry(channel)
            .or_insert_with(|| Lane::start(app, channel.name(), QUEUE_LIMIT, 1))
            .clone()
    }
}

/// Queue an answer for each of its channels. It waits for no network.
pub async fn deliver(app: &Arc<AppState>, out: Outgoing) {
    let Outgoing {
        heading,
        text,
        to,
        keeper,
        row,
        question,
    } = out;
    if to.is_empty() {
        return;
    }
    let session = app_session(app);
    // Masked now, while the account it may name is the one connected.
    let laid = app.blocking(move |ctx| {
        let asks = question.map(|asks| Arc::new(asks.masked(|text| masked(ctx, text))));
        let question = asks.clone().map(|asks| Question { asks, keeper, row });
        let answer = Answer::new(&heading, &text).masked(|text| masked(ctx, text));
        let answered_there = answer.clone().ending(questions::ANSWER_HERE);
        let mut texts = Vec::new();
        for channel in to.channels() {
            let asked = match &question {
                Some(question) => questions::asked(ctx, *channel, question)?,
                None => None,
            };
            let answer = asked.as_ref().map_or(&answer, |_| &answered_there);
            texts.push((*channel, laid_out(*channel, answer), asked));
        }
        Ok((texts, asks))
    });
    let (laid, asks) = match laid.await {
        Ok(laid) => laid,
        Err(e) => {
            tracing::error!("An agent's answer could not be laid out to be sent: {}", e);
            return;
        }
    };
    for (channel, text, asked) in laid {
        let session = session.clone();
        let asks = asks.clone();
        let alert = asks.clone();
        let job = move |app: Arc<AppState>| {
            async move {
                let outcome = if session.is_some() && session == app_session(&app) {
                    send(&app, channel, text).await
                } else {
                    SIGNED_OUT.into()
                };
                if let Some(asked) = asked.filter(|_| outcome == DELIVERED) {
                    questions::hold(&app, asked);
                }
                ended(&app, keeper, row, channel, &outcome).await;
                if let Some(asks) = asks.filter(|_| outcome != DELIVERED && outcome != SIGNED_OUT) {
                    alert_instead(&app, asks, channel).await;
                }
            }
            .boxed()
        };
        if !app.agent.also_send().of(app, channel).submit(Box::new(job)) {
            let why = format!(
                "Too many answers are waiting for {}, so this one was not sent.",
                channel.label()
            );
            ended(app, keeper, row, channel, &why).await;
            if let Some(asks) = alert {
                alert_instead(app, asks, channel).await;
            }
        }
    }
}

/// `channel` did not take the answer, so it gets the alert that the question
/// waits, as any channel the answer did not go to.
async fn alert_instead(app: &Arc<AppState>, asks: Arc<Asks>, channel: ChannelName) {
    let missed = app.blocking(move |ctx| {
        let item = NewItem {
            bot_id: asks.bot,
            ..NewItem::new(
                "",
                Kind::Question,
                TurnOrigin::Routine.as_str(),
                &asks.subject,
                &one_line(&asks.question, PREVIEW_CHARS),
            )
        };
        inbox::missed(&*ctx.sqlite.conn()?, &item, channel)
    });
    match missed.await {
        Ok(after) => inbox::tell(app, after),
        Err(e) => tracing::error!("The alert of an automation's question was not sent: {}", e),
    }
}

fn app_session(app: &AppState) -> Option<String> {
    crate::session::of_the_app(app).map(|(session, _)| session)
}

async fn ended(
    app: &Arc<AppState>,
    keeper: &'static dyn Keeper,
    row: i64,
    channel: ChannelName,
    outcome: &str,
) {
    if outcome != DELIVERED {
        tracing::warn!(
            "An agent's answer was not sent to {}: {}",
            channel.label(),
            outcome
        );
    }
    keeper.sent(app, row, channel, outcome).await;
}

/// Send `text` to one channel now: [`DELIVERED`], or why it was not.
async fn send(app: &Arc<AppState>, channel: ChannelName, text: String) -> String {
    let label = channel.label();
    match app.blocking(move |ctx| keeps_out(ctx, channel)).await {
        Ok(None) => {}
        Ok(Some(why)) => return why,
        Err(e) => {
            tracing::error!("How {} stands could not be read: {}", label, e);
            return BROKE.into();
        }
    }
    let taken = match channel.webhook() {
        Some(kind) => {
            let result = post_to_saved(app, kind, &kind.render_text(&text)).await;
            if !result.delivered {
                return result.message;
            }
            true
        }
        None if channel == ChannelName::Telegram => telegram(app, &text).await,
        None => app.messaging.whatsapp.send_alert(app, &[], &text).await,
    };
    if taken {
        DELIVERED.into()
    } else {
        format!("{label} did not accept the message. Check it on its page in OpenAlgo.")
    }
}

async fn telegram(app: &Arc<AppState>, text: &str) -> bool {
    let linked = app.blocking(|ctx| Ok(TelegramService::alert_recipient(ctx)));
    match linked.await {
        Ok(Some(id)) => app.messaging.telegram.send_alert(app, id, text).await,
        _ => false,
    }
}

/// Why `channel` carries nothing now, in words the trader can act on.
fn keeps_out(app: &AppState, channel: ChannelName) -> crate::error::Result<Option<String>> {
    let label = channel.label();
    if !status(app, channel)?.configured {
        return Ok(Some(format!(
            "{label} is not set up. Set it up on its page in OpenAlgo, or untick it here."
        )));
    }
    if !settings::settings_for(app, channel).enabled {
        return Ok(Some(format!(
            "{label} alerts are turned off on the Alerts page."
        )));
    }
    let stopped =
        format!("{label} bot is stopped, so nothing was sent. Start it on its page in OpenAlgo.");
    Ok(match channel {
        ChannelName::Telegram if !TelegramService::is_bot_active(app) => Some(stopped),
        ChannelName::Telegram if TelegramService::alert_recipient(app).is_none() => {
            Some(NO_TELEGRAM_ACCOUNT.into())
        }
        ChannelName::WhatsApp if !app.messaging.whatsapp.is_ready(app) => {
            let why = app.messaging.whatsapp.unavailable_reason();
            Some(why.map_or(stopped, str::to_string))
        }
        _ => None,
    })
}
