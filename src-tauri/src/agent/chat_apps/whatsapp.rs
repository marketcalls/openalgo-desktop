//! The trader's chat with themselves in WhatsApp ("Message yourself"), as the
//! device linked to OpenAlgo sees it (the web's
//! `services/agent/whatsapp_chat.py`). The messaging module hands over what
//! the owner typed there and nothing else.
//!
//! - **No code pairs it.** The device is the trader's own by now, so they turn
//!   it on from the settings page. The pairing is of that device as it was
//!   linked: linked again, by anybody, it is another account, nobody paired.
//!   What is written here comes with the linking it came by, and is answered
//!   through a client of that linking only.
//! - **Approve and Deny are typed**, since a linked device sends no buttons,
//!   with the number that stands below the request.
//!   Desktop: the web takes a bare "approve" for the newest request. One that
//!   arrives while the trader types would be approved unread; the number says
//!   which was meant, and only who has read a request knows its number.
//! - Without a pairing only the agent's own commands are answered: the chat
//!   with oneself is often a notebook.

use super::bridge::{self, ENDED};
use super::commands::{self, Command};
use super::messenger::{tell, Attached, Delivery, Messenger, Out, Still};
use super::pairing;
use super::store::Account;
use crate::messaging::channels::ChannelName;
use crate::messaging::whatsapp::db::{Linking, WaConfig};
use crate::messaging::whatsapp::files::ForOwner;
use crate::messaging::ReplyClass;
use crate::state::AppState;
use async_trait::async_trait;
use std::sync::Arc;

pub(super) const MESSAGE_CHARS: usize = 3500;
/// The largest file that is sent. WhatsApp takes more; this is what OpenAlgo
/// holds in memory for it.
pub(super) const FILE_BYTES: u64 = 50 * 1024 * 1024;
/// The one chat that is read: the web's `SELF_CHAT`.
const SELF_CHAT: &str = "self";

const NOT_ON: &str =
    "Your bots are not on WhatsApp. Turn them on in OpenAlgo: Agent, Settings, Chat apps.";
const WHICH_ONE: &str = "Send approve or deny with the number below the request, such as \
     approve 123, so that it answers the one you mean.";

/// The account in WhatsApp a linking is; none for one that does not say whose
/// it is, or when it was made.
fn account_of(linking: &Linking) -> Option<Account> {
    Some(Account {
        app: ChannelName::WhatsApp,
        id: linking.owner.clone()?,
        chat: SELF_CHAT.into(),
        // SECURITY: when it was linked is part of who it is. A phone that is
        // linked later reaches nothing this one was allowed.
        through: linking.at.clone()?,
        label: "Your WhatsApp".into(),
        reply_to: None,
    })
}

/// The device that is linked now, as the trader's account in WhatsApp; none
/// when `user` is not who linked it.
pub(super) fn linked_to(device: &WaConfig, user: &str) -> Option<Account> {
    let mut account = account_of(&device.linking()?).filter(|a| a.id == user)?;
    let phone = device.own_phone.as_deref().filter(|p| !p.is_empty());
    if let Some(phone) = phone {
        account.label = format!("+{}", phone);
    }
    Some(account)
}

/// The command a message is, if it is one of the agent's own.
fn command(text: &str) -> Option<Command> {
    let mut words = text.strip_prefix('/')?.split_whitespace();
    let name = words.next()?.to_lowercase();
    let args: Vec<String> = words.map(String::from).collect();
    Command::of_the_bots(&name, &args)
}

pub(crate) fn is_command(text: &str) -> bool {
    command(text).is_some()
}

/// A typed answer to a request.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    approve: bool,
    /// Which one; none when it was not said.
    number: Option<u16>,
}

/// The answer a message is, if it is one and nothing more: "Approve 123".
fn answer(text: &str) -> Option<Answer> {
    let text = text.to_lowercase();
    let mut words = text.trim_end_matches(['.', '!']).split_whitespace();
    let approve = match words.next()? {
        "approve" => true,
        "deny" => false,
        _ => return None,
    };
    let number = match words.next() {
        None => None,
        Some(number) => Some(number.parse().ok()?),
    };
    words.next().is_none().then_some(Answer { approve, number })
}

/// A message the owner typed in their chat with themselves: a command, an
/// answer to a request, or words for their bot. `linking` is the one of the
/// client it came by.
pub(crate) async fn take(app: &Arc<AppState>, linking: &Linking, text: String) {
    let Some(account) = account_of(linking) else {
        return;
    };
    let paired = match pairing::of(app, &account).await {
        Ok(paired) => paired.is_some(),
        Err(e) => {
            tracing::error!("A pairing could not be read: {}", e);
            return;
        }
    };
    let (command, answer) = (command(&text), answer(&text));
    if command.is_none() && (answer.is_none() || !paired) {
        bridge::take(app, account, text).await;
        return;
    }
    let who = format!("wa:{}:agent", account.id);
    let replies = app.agent.chat_apps().replies();
    if !replies.allow(&who, ReplyClass::Member, app.now()) {
        return;
    }
    match (command, answer) {
        (Some(_), _) if !paired => tell(app, &account, NOT_ON).await,
        (Some(command), _) => {
            let said = commands::run(app, &account, true, command).await;
            tell(app, &account, &said.text(ChannelName::WhatsApp)).await;
        }
        (None, Some(answer)) => decide(app, account, answer, text).await,
        (None, None) => {}
    }
}

/// Take a typed answer. With no request sent it is a message like any other.
async fn decide(app: &Arc<AppState>, account: Account, answer: Answer, text: String) {
    let cards = &app.agent.chat_apps().cards;
    let Some(number) = answer.number else {
        if cards.any_of(&account, app.now()) {
            tell(app, &account, WHICH_ONE).await;
        } else {
            bridge::take(app, account, text).await;
        }
        return;
    };
    let Some(token) = cards.numbered(&account, number, app.now()) else {
        tell(app, &account, ENDED).await;
        return;
    };
    // In a task of its own: the owner's other messages do not wait for what it
    // sets going.
    let me = app.clone();
    app.spawn(async move {
        if let Some(said) = bridge::press(&me, &account, &token, answer.approve).await {
            tell(&me, &account, &said.text).await;
        }
    });
}

/// Writes to the trader's chat with themselves.
pub(super) struct WhatsApp {
    app: Arc<AppState>,
    /// The one the account is of: nothing goes out through a client of
    /// another.
    linking: Linking,
}

impl WhatsApp {
    pub(super) fn to(app: &Arc<AppState>, account: &Account) -> WhatsApp {
        WhatsApp {
            app: app.clone(),
            linking: Linking {
                owner: Some(account.id.clone()),
                at: Some(account.through.clone()),
            },
        }
    }

    async fn send_file(&self, file: &Attached, still: &dyn Still) -> Delivery {
        let to_send = ForOwner {
            name: file.name.clone(),
            mime: file.media.mime,
            bytes: file.bytes.clone(),
            caption: file.caption.clone(),
        };
        let whatsapp = &self.app.messaging.whatsapp;
        let sent = whatsapp.send_file_to_owner(&self.linking, to_send, still.goes());
        match sent.await {
            Ok(()) => Delivery::Taken,
            Err(why) => {
                tracing::warn!(
                    "A file of an agent's answer did not reach WhatsApp: {}",
                    why
                );
                Delivery::Not
            }
        }
    }
}

/// `text` as WhatsApp shows it letter for letter: in a block, where its marks
/// draw nothing. None for a text that would end the block.
pub(super) fn as_written(text: &str) -> Option<String> {
    (!text.contains('`')).then(|| format!("```{}```", text))
}

#[async_trait]
impl Messenger for WhatsApp {
    async fn send(&self, what: &Out<'_>) -> Delivery {
        let message = match what {
            Out::Words(text) | Out::Bots { text, .. } => text.to_string(),
            Out::Request {
                text,
                button,
                can_approve,
            } => {
                let shown = as_written(text).unwrap_or_else(|| text.to_string());
                let number = button.number;
                let how = match can_approve {
                    true => format!("Reply approve {number} or deny {number}."),
                    false => format!("Reply deny {number}."),
                };
                format!("{}\n\n{}", shown, how)
            }
            Out::File { file, still } => return self.send_file(file, *still).await,
        };
        let whatsapp = &self.app.messaging.whatsapp;
        let sent = whatsapp.send_to_owner(&self.app, &self.linking, &message);
        let report = sent.await;
        if !report.failed.is_empty() {
            tracing::warn!("An agent's message did not reach WhatsApp");
        }
        match report.sent.is_empty() {
            true => Delivery::Not,
            false => Delivery::Taken,
        }
    }

    /// A linked device shows nobody typing: the answer is the only sign.
    async fn working(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web's `_decision`, and the number.
    #[test]
    fn an_answer_is_one_word_and_a_number_and_nothing_more() {
        let of = |approve, number| Some(Answer { approve, number });
        assert_eq!(answer("approve 123"), of(true, Some(123)));
        assert_eq!(answer("Approve  123."), of(true, Some(123)));
        assert_eq!(answer("DENY 7!"), of(false, Some(7)));
        assert_eq!(answer("approve"), of(true, None));
        assert_eq!(answer("deny."), of(false, None));
        for words in [
            "approve it",
            "approve 123 please",
            "I approve 123",
            "approved 123",
            "approve 123 124",
            "approve -1",
            "approve 99999999",
            "",
        ] {
            assert_eq!(answer(words), None, "{}", words);
        }
    }

    /// The web's `test_the_agents_commands_go_to_it_and_the_rest_stay_with_the_bot`.
    #[test]
    fn only_the_agents_own_commands_are_taken() {
        for text in ["/new", "/STOP", "/bots", "/bot 2", "/bot"] {
            assert!(is_command(text), "{}", text);
        }
        for text in [
            "/closeall",
            "/help",
            "/pair ABCD",
            "/unpair",
            "/",
            "new",
            "bot 2",
        ] {
            assert!(!is_command(text), "{}", text);
        }
    }

    #[test]
    fn a_device_linked_again_is_another_account() {
        let linked = |device: &WaConfig, before: &Account| {
            linked_to(device, "trader").is_some_and(|now| now.is(before))
        };
        let mut device = WaConfig {
            is_paired: true,
            own_phone: Some("919800000000".into()),
            owner_username: Some("trader".into()),
            paired_at: Some("2027-01-04 05:00:00".into()),
            ..WaConfig::default()
        };
        let account = linked_to(&device, "trader").unwrap();
        assert_eq!(account.label, "+919800000000");
        assert!(linked(&device, &account));
        assert!(linked_to(&device, "someone").is_none());

        device.paired_at = Some("2027-01-04 05:00:01".into());
        assert!(!linked(&device, &account));
        device.paired_at = Some("2027-01-04 05:00:00".into());
        device.is_paired = false;
        assert!(!linked(&device, &account));
    }

    #[test]
    fn a_request_is_shown_letter_for_letter_or_not_at_all() {
        let text = "Strategy: *my* _own_ ~one~";
        assert_eq!(as_written(text).unwrap(), format!("```{}```", text));
        assert_eq!(as_written("Strategy: ```x"), None);
        assert_eq!(as_written("Strategy: x`"), None);
    }
}
