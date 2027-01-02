//! Messages the trader sends into an answer while it is written (the web's
//! `services/agent/steering.py` and `steering_rounds.py`, openalgo#2605).
//!
//! The run takes them in between two rounds of the model, never inside a
//! batch of tool calls. One that comes while the last words are written is
//! taken in as well, and the same answer goes on with it. An answer that
//! paused for an approval, failed or was stopped takes none any more; those
//! messages wait in the chat ([`crate::agent::follow_ups`]).
//!
//! A message is text for the model and nothing else: no approval is read
//! from it. It leaves the waiting list in the transaction that stores it as
//! a question, so it is waiting or asked, never both and never neither.

use super::output::FrameOut;
use super::turn::Turn;
use crate::agent::contract::frames::{Frame, NoticeLevel, WireId};
use crate::agent::contract::tool::ToolCtx;
use crate::agent::events;
use crate::agent::follow_ups::store::{self, AnswerSoFar};
use crate::agent::usage::spend_cap;
use genai::chat::ChatMessage;
use parking_lot::Mutex;

/// The switches of the composer a question is sent with, and its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    pub trading: bool,
    pub web_search: bool,
    /// Sent in the panel beside the chart, whose answers have the chart's
    /// tools. A chat begun there is open on the Agent page too, and a message
    /// typed on one page is never given what the other's answer has.
    pub beside_chart: bool,
}

/// One message on its way into an answer.
#[derive(Debug, Clone)]
pub struct Steered {
    /// Its rows in the waiting list.
    pub ids: Vec<i64>,
    /// The trader's words, as the chat shows them.
    pub words: String,
    /// What the model reads: the words, and the chart beside them.
    pub told: String,
    /// The browser session that sent it.
    pub session: String,
}

#[derive(Debug, Default)]
struct Open {
    /// The answer's own switches while it takes messages.
    switches: Option<Switches>,
    /// The bot that answers; none is the built-in one.
    bot: Option<i64>,
    messages: Vec<Steered>,
}

/// What one answer is sent while it is written. Closed until the run opens
/// it.
#[derive(Debug, Default)]
pub struct Steering(Mutex<Open>);

impl Steering {
    /// Take messages from here on, for the answer of `bot`.
    pub fn open(&self, switches: Switches, bot: Option<i64>) {
        let mut open = self.0.lock();
        open.switches = Some(switches);
        open.bot = bot;
    }

    /// The answer's switches while it takes messages of a chat of `bot`; none
    /// once it takes none, and when another bot is the one that answers: the
    /// chat's was deleted meanwhile.
    pub fn takes(&self, bot: Option<i64>) -> Option<Switches> {
        let open = self.0.lock();
        open.switches.filter(|_| open.bot == bot)
    }

    /// Hand a message over; false once the answer takes no more.
    pub fn put(&self, message: Steered) -> bool {
        let mut open = self.0.lock();
        if open.switches.is_none() {
            return false;
        }
        open.messages.push(message);
        true
    }

    /// The messages to take in before the next round of the model.
    pub fn take(&self) -> Vec<Steered> {
        std::mem::take(&mut self.0.lock().messages)
    }

    /// Whether the trader has written something that is not taken in yet.
    pub fn waits(&self) -> bool {
        !self.0.lock().messages.is_empty()
    }

    /// The model is done: the messages still to take in, or none and no more
    /// are taken. One step, so a message is either given here or refused by
    /// [`Steering::put`].
    pub fn settle(&self) -> Vec<Steered> {
        let mut open = self.0.lock();
        if open.messages.is_empty() {
            open.switches = None;
        }
        std::mem::take(&mut open.messages)
    }

    /// Take no more, and drop what was not taken in: it waits in the chat.
    pub fn close(&self) {
        *self.0.lock() = Open::default();
    }

    /// Browser sessions ended: what they sent is not taken in.
    pub fn sessions_ended(&self, ended: &[String]) {
        self.0
            .lock()
            .messages
            .retain(|m| !ended.contains(&m.session));
    }
}

impl Turn<'_> {
    /// Take messages in: each is a question of its own in the chat, and the
    /// model reads them as one. Whether any was.
    pub(super) async fn take_in(&mut self, sent_in: Vec<Steered>, out: &mut FrameOut) -> bool {
        if sent_in.is_empty() {
            return false;
        }
        let ctx = self.calls.ctx;
        // A question asked now, so the month's limit counts for it. At the
        // limit it waits, and the chat says why when it is started.
        match spend_cap::check(&ctx.app, self.model).await {
            Ok(None) => {}
            Ok(Some(message)) => out.send(Frame::Notice {
                level: NoticeLevel::Warning,
                message,
            }),
            Err(_) => {
                out.turn().steering().close();
                return false;
            }
        }
        let mut told = Vec::new();
        for message in sent_in {
            if let Some(frame) = stored(ctx, &message, out).await {
                out.send(frame);
                ctx.operator_message.add(&message.words);
                told.push(message.told);
            }
        }
        if told.is_empty() {
            return false;
        }
        self.calls.repeats.clear();
        self.calls.trader_wrote();
        self.messages.push(ChatMessage::user(told.join("\n\n")));
        true
    }
}

/// Store the answer so far, then the message: what follows is a new answer
/// of the same run, so the chat reads the same live and when it is opened
/// later. None when it could not be stored, and the message goes on waiting.
async fn stored(ctx: &ToolCtx, message: &Steered, out: &mut FrameOut) -> Option<Frame> {
    let conversation = ctx.conversation_id?;
    // Taken apart before the wait: a stop that comes during it still stores
    // what follows, and only that.
    let before = out.recorder.split();
    let answer = before.has_content().then(|| AnswerSoFar {
        content: before.content().to_string(),
        tools: before.tools(),
        notices: before.sidecar(),
    });
    let (ids, words, now) = (message.ids.clone(), message.words.clone(), ctx.app.now());
    let rows = ctx
        .app
        .blocking(move |c| {
            store::take_in(
                &*c.sqlite.conn()?,
                conversation,
                &ids,
                &words,
                answer.as_ref(),
                now,
            )
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!(
                "A message sent into the answer of conversation {} could not be stored: {}",
                conversation,
                e
            );
            None
        });
    let Some(rows) = rows else {
        out.recorder.rejoin(before);
        return None;
    };
    ctx.app
        .agent
        .follow_ups()
        .forget(conversation, &message.ids);
    events::queue_changed(&ctx.app, conversation);
    Some(Frame::Steered {
        content: message.words.clone(),
        message_id: WireId::Number(rows.question),
        answer_id: rows.answer.map(WireId::Number).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Switches = Switches {
        trading: false,
        web_search: true,
        beside_chart: false,
    };

    fn message(id: i64, session: &str) -> Steered {
        Steered {
            ids: vec![id],
            words: format!("m{}", id),
            told: format!("m{}", id),
            session: session.into(),
        }
    }

    fn ids(taken: Vec<Steered>) -> Vec<i64> {
        taken.into_iter().flat_map(|m| m.ids).collect()
    }

    /// The web's `test_a_message_is_taken_between_rounds_and_recorded_once`
    /// and `test_a_turn_that_settled_refuses_a_message`.
    #[test]
    fn a_message_is_given_out_once_or_refused() {
        let s = Steering::default();
        assert!(!s.put(message(1, "a")), "the run has not begun");
        s.open(ON, Some(3));
        assert_eq!(s.takes(Some(3)), Some(ON));
        // The chat is another bot's, or the built-in one's, by now.
        assert_eq!((s.takes(None), s.takes(Some(4))), (None, None));
        assert!(s.put(message(1, "a")) && s.put(message(2, "a")));
        assert_eq!(ids(s.take()), [1, 2]);
        assert!(s.take().is_empty());
        assert!(s.put(message(3, "a")), "while the last words are written");
        assert_eq!(ids(s.settle()), [3]);
        assert!(s.put(message(4, "a")), "the answer goes on with it");
        assert_eq!(ids(s.settle()), [4]);
        assert!(s.settle().is_empty());
        assert!(!s.put(message(5, "a")), "the answer is over");
        assert_eq!(s.takes(Some(3)), None);
    }

    #[test]
    fn what_an_ended_answer_or_session_was_sent_is_not_taken_in() {
        let s = Steering::default();
        s.open(ON, None);
        s.put(message(1, "a"));
        s.put(message(2, "b"));
        s.sessions_ended(&["a".to_string()]);
        assert_eq!(ids(s.take()), [2]);
        s.put(message(3, "b"));
        s.close();
        assert!(s.take().is_empty() && s.settle().is_empty());
        assert!(!s.put(message(4, "b")));
    }
}
