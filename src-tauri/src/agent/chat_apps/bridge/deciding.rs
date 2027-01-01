//! A request for the trader's approval in a chat app, and the press that
//! answers it (the web's `chat_bridge.offer` and `decide`).
//!
//! SECURITY: what may be approved from a phone, and by whom, is decided here
//! and nowhere else in the chat apps.
//!
//! - It is offered and answered only in the account's own chat with the bot,
//!   never where others read along.
//! - It is offered only while the trader has trading on for the app; with it
//!   off the app is told that a request waits, and nothing of it.
//! - It is approved there only when all of it was shown (`card`).
//! - A press is taken only from the account it was sent to, in the pairing and
//!   the session it was sent in (`held`), which the claim reads again
//!   ([`Only`](crate::agent::chat::approval::Only)).
//! - It is given as in the Inbox ([`answering::press`]), by the one claim of
//!   its run: once, whoever gives it, and not after its time, in another mode
//!   or with another account.

use super::{paused_here, reached, signed_out, Reached, Turn};
use crate::agent::chat::approval::SENT_BEFORE;
use crate::agent::chat_apps::card;
use crate::agent::chat_apps::held::Card;
use crate::agent::chat_apps::messenger::{self, Out};
use crate::agent::chat_apps::store::{Account, Pairing};
use crate::agent::inbox::answering;
use crate::agent::leaving::masked;
use crate::state::AppState;
use std::sync::Arc;

/// A request with its details in OpenAlgo only.
const WAITS_IN_OPENALGO: &str =
    "Your bot asks for your approval. The request waits for you in OpenAlgo.";
const APPROVED: &str = "Approved. Your bot goes on.";
const DENIED: &str = "Denied. Your bot is told.";
pub(in crate::agent::chat_apps) const ENDED: &str =
    "That request has ended, or was answered already.";
const ONLY_THERE: &str = "This request can only be approved in OpenAlgo.";
const NOT_DECIDED: &str = "OpenAlgo could not take that answer. Answer it in OpenAlgo.";

/// What a press of a request's button came to.
pub(crate) struct Pressed {
    pub text: String,
    /// The request still waits, and its buttons with it.
    pub waits: bool,
}

impl Pressed {
    fn over(text: impl Into<String>) -> Option<Pressed> {
        Some(Pressed {
            text: text.into(),
            waits: false,
        })
    }

    fn waits(text: impl Into<String>) -> Option<Pressed> {
        Some(Pressed {
            text: text.into(),
            waits: true,
        })
    }
}

impl Turn {
    /// Tell the app that the answer waits for the trader: the request with its
    /// buttons, or that there is one.
    pub(super) async fn offer(
        &self,
        app: &Arc<AppState>,
        run_id: &str,
        level: Option<&str>,
    ) -> bool {
        let Ok(Reached::Bots(pairing, session)) = reached(app, &self.account).await else {
            return false;
        };
        if pairing.id != self.pairing || session != self.session {
            return false;
        }
        if !pairing.trading || !self.account.is_private() {
            return self.send(app, WAITS_IN_OPENALGO).await;
        }
        let Some((shown, item)) = self.request(app, run_id, level).await else {
            return self.send(app, WAITS_IN_OPENALGO).await;
        };
        let cards = &app.agent.chat_apps().cards;
        let sent_to = Card {
            account: self.account.clone(),
            tie: pairing.tie(),
            session,
            item,
            can_approve: shown.can_approve,
        };
        let button = cards.hold(sent_to, app.now());
        let request = Out::Request {
            text: &shown.text,
            button: &button,
            can_approve: shown.can_approve,
        };
        let sent = self.deliver(app, &request).await;
        if !sent {
            cards.drop_one(&button.token);
        }
        sent
    }

    /// The request of a run as it may leave, and its item; none when it waits
    /// no more or cannot be read.
    async fn request(
        &self,
        app: &Arc<AppState>,
        run_id: &str,
        level: Option<&str>,
    ) -> Option<(card::Shown, i64)> {
        let asked = answering::approval_of(app, &self.caller(), run_id).await;
        let item = asked.ok().flatten()?;
        let (paused, _) = item.paused?;
        let (level, kind) = (level.map(str::to_string), self.account.app);
        let shown = app.blocking(move |ctx| {
            let whole = |text: &str| messenger::shows_whole(kind, text);
            let mut shown = card::of(&paused, level.as_deref(), |t| masked(ctx, t), whole);
            shown.text = masked(ctx, &shown.text);
            Ok(shown)
        });
        Some((shown.await.ok()?, item.id))
    }
}

/// `account` pressed Approve or Deny of the request `token` is of: what it is
/// told, and none for somebody who is told nothing.
pub(crate) async fn press(
    app: &Arc<AppState>,
    account: &Account,
    token: &str,
    approve: bool,
) -> Option<Pressed> {
    if !account.is_private() {
        return None;
    }
    let (pairing, session) = match reached(app, account).await {
        Ok(Reached::Bots(pairing, session)) => (pairing, session),
        Ok(Reached::Nobody) => return None,
        Ok(Reached::SignedOut) => return Pressed::waits(signed_out(app, account)?),
        // What was sent before the pause is not answered after it either.
        Ok(Reached::Paused(pairing)) => return Pressed::over(paused_here(app, &pairing).await),
        Err(e) => {
            tracing::error!("A pressed button was not taken: {}", e);
            return Pressed::waits(NOT_DECIDED);
        }
    };
    let cards = &app.agent.chat_apps().cards;
    let Some(card) = cards.of(token, app.now()) else {
        return Pressed::over(ENDED);
    };
    if !card.is_for(&pairing, &session) {
        cards.drop_one(token);
        return Pressed::over(SENT_BEFORE);
    }
    if approve && !card.can_approve {
        return Pressed::waits(ONLY_THERE);
    }
    decide(app, pairing, session, &card, approve).await
}

async fn decide(
    app: &Arc<AppState>,
    pairing: Pairing,
    session: String,
    card: &Card,
    approve: bool,
) -> Option<Pressed> {
    let turn = Turn {
        account: card.account.clone(),
        pairing: pairing.id,
        user: pairing.user,
        session,
    };
    let caller = turn.caller();
    let sent_to = (card.account.clone(), card.tie);
    let given = answering::press(app, &caller, card.item, approve, sent_to).await;
    let refused = match given {
        Ok(given) => {
            if let Some(frames) = given.frames {
                turn.follow(app, frames);
            }
            return Pressed::over(if approve { APPROVED } else { DENIED });
        }
        Err(refused) => refused,
    };
    // A chat that still answers, a bot without a model: it can be pressed
    // again. Anything else has ended it, and the answer says how.
    let waits = answering::waits(app, &caller, card.item).await;
    Some(Pressed {
        text: refused.message().to_string(),
        waits,
    })
}
