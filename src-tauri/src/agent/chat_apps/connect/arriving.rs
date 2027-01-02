//! What a member typed to the trader's own bot in Slack or Discord: words for
//! a bot, or a command (the web's `slack_chat.on_event` and
//! `discord_chat.on_message`, the half they share).
//!
//! SECURITY: only the account the trader paired is answered, in the chat it was
//! paired in. Of anybody else only a code is read: in a chat of their own with
//! the bot it may pair them, and where others can read it, it ends.

use super::saved::claim_event;
use super::Live;
use crate::agent::chat_apps::bots::picked;
use crate::agent::chat_apps::bridge;
use crate::agent::chat_apps::commands::{self, Command, Said};
use crate::agent::chat_apps::messenger::{tell, tell_with};
use crate::agent::chat_apps::store::Account;
use crate::agent::chat_apps::{codes, pairing, slack};
use crate::messaging::channels::ChannelName;
use crate::messaging::ReplyClass;
use crate::state::AppState;
use std::sync::Arc;

const NOT_RECORDED: &str = "OpenAlgo could not record this message, so nothing was done with it. \
     Send it again in a moment.";

/// A message, as its app handed it over.
pub(in crate::agent::chat_apps) struct Typed {
    pub account: Account,
    pub words: String,
    /// The event it came with, in an app that sends one again after a restart
    /// of OpenAlgo.
    pub event: Option<String>,
}

/// Whether `account` is paired; none when that could not be read.
pub(in crate::agent::chat_apps) async fn is_paired(
    app: &Arc<AppState>,
    account: &Account,
) -> Option<bool> {
    match pairing::of(app, account).await {
        Ok(paired) => Some(paired.is_some()),
        Err(e) => {
            tracing::error!("A pairing could not be read: {}", e);
            None
        }
    }
}

/// Whether one more command of the account is answered: those of an account
/// that is not paired count apart, so that they never use up the trader's.
pub(in crate::agent::chat_apps) fn may_answer(
    app: &AppState,
    account: &Account,
    paired: bool,
) -> bool {
    let chats = app.agent.chat_apps();
    let replies = match paired {
        true => chats.replies(),
        false => chats.connections().strangers(),
    };
    let who = format!("{}:{}:agent", account.app.name(), account.id);
    replies.allow(&who, ReplyClass::Member, app.now())
}

/// A message typed where others can read it: whether it held a code, which
/// then ends. Whoever wrote it, it can only be the trader's.
pub(in crate::agent::chat_apps) fn burn(app: &AppState, words: &str) -> bool {
    let words: Vec<&str> = words.split_whitespace().collect();
    let code = match words.split_first() {
        Some((first, code)) if first.trim_start_matches('/').eq_ignore_ascii_case("pair") => {
            code.concat()
        }
        _ => words.concat(),
    };
    codes::is_one(&code) && app.agent.chat_apps().codes().burn(&code)
}

/// Take a message of `typed.account`.
pub(in crate::agent::chat_apps) async fn take(app: &Arc<AppState>, live: &Live, typed: Typed) {
    let Typed {
        mut account,
        words,
        event,
    } = typed;
    let private = account.is_private();
    if !private && burn(app, &words) {
        tell(app, &account, &Said::Burnt.text(account.app)).await;
        return;
    }
    let Some(paired) = is_paired(app, &account).await else {
        return;
    };
    let command = Command::typed(&words, paired);
    let pairs = matches!(command, Some(Command::Pair(_)));
    if !paired && !(pairs && private) {
        return;
    }
    if let Some(event) = event.filter(|_| paired) {
        let kind = account.app;
        let claimed = app.blocking(move |c| claim_event(&*c.sqlite.conn()?, kind, &event));
        match claimed.await {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                tracing::error!("A message from {} was not recorded: {}", kind.label(), e);
                tell(app, &account, NOT_RECORDED).await;
                return;
            }
        }
    }
    let Some(command) = command else {
        bridge::take(app, account, words).await;
        return;
    };
    if !may_answer(app, &account, paired) {
        return;
    }
    if pairs && account.app == ChannelName::Slack {
        account.label = slack::api::name_of(app, live, &account.id).await;
    }
    let said = commands::run(app, &account, private, command).await;
    let text = said.text(account.app);
    tell_with(app, &account, &text, said.choices()).await;
}

/// What a pressed button of OpenAlgo's asks.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::agent::chat_apps) enum Press {
    /// An answer to the request of this token.
    Answer { token: String, approve: bool },
    /// To talk to the bot it names.
    TalkTo(String),
}

impl Press {
    /// What a button carrying `data` asks; none for one that is not
    /// OpenAlgo's.
    pub(in crate::agent::chat_apps) fn of(data: &str) -> Option<Press> {
        use crate::agent::chat_apps::held::answer_in;
        if let Some((token, approve)) = answer_in(data) {
            let token = token.into();
            return Some(Press::Answer { token, approve });
        }
        picked(data).map(|bot| Press::TalkTo(bot.into()))
    }

    /// Do it for `account`: what is said of it, and whether the buttons may be
    /// pressed again; none for somebody who is told nothing.
    pub(in crate::agent::chat_apps) async fn take(
        self,
        app: &Arc<AppState>,
        account: &Account,
    ) -> Option<(String, bool)> {
        match self {
            Press::Answer { token, approve } => {
                let said = bridge::press(app, account, &token, approve).await?;
                Some((said.text, said.waits))
            }
            Press::TalkTo(bot) => {
                let private = account.is_private();
                let said = commands::run(app, account, private, Command::TalkTo(bot)).await;
                let text = said.text(account.app);
                (!text.is_empty()).then_some((text, false))
            }
        }
    }
}
