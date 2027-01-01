//! What an account tells OpenAlgo from a chat app with a command, and the
//! words it is answered with (the web's `services/agent/chat_app_commands.py`
//! and the command replies of `telegram_chat.py`).
//!
//! Every app takes the same commands. Telegram's begin with a slash, and its
//! replies name them so ([`Said::text`]).

use super::bots::{self, Choice};
use super::bridge::{self, Reached};
use super::store::Account;
use super::{codes, pairing};
use crate::agent::bots::of_ref;
use crate::agent::usage;
use crate::error::AppError;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use std::sync::Arc;

/// Bots offered as buttons; the rest are picked by their number (the web's
/// `MAX_BOT_BUTTONS`).
const MOST_BUTTONS: usize = 20;

/// A command as an app read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// The code as it was typed; empty asks how.
    Pair(String),
    Unpair,
    /// The next message opens a new chat.
    New,
    /// Stop the answer being written.
    Stop,
    /// List the bots.
    Bots,
    /// Talk to the bot with this number in the list.
    Bot(usize),
    /// Talk to the bot a button names ([`bots::picked`]).
    TalkTo(String),
    /// This week's usage.
    Usage,
    Help,
}

impl Command {
    /// The command `name` with `args` is, of those about the bots a paired
    /// account talks to. "bot" without a number that can be read lists them.
    pub(crate) fn of_the_bots(name: &str, args: &[String]) -> Option<Command> {
        match name {
            "new" => Some(Command::New),
            "stop" => Some(Command::Stop),
            "bots" => Some(Command::Bots),
            "usage" => Some(Command::Usage),
            "bot" => match args {
                [number] => Some(number.parse().map_or(Command::Bots, Command::Bot)),
                _ => Some(Command::Bots),
            },
            _ => None,
        }
    }

    /// The command a message in Slack or Discord is, with a slash or without
    /// one; none when it is words for a bot (the web's `parse`). A command
    /// stands alone, so a sentence that begins with its name is not one.
    /// Desktop: the "pair" of a `paired` account is one only with a code. The
    /// web takes "pair trades in BANKNIFTY?" for a wrong one.
    pub(super) fn typed(text: &str, paired: bool) -> Option<Command> {
        let mut words = text.split_whitespace();
        let name = words.next()?.to_lowercase();
        let name = name.strip_prefix('/').unwrap_or(&name);
        let rest: Vec<String> = words.map(String::from).collect();
        match (name, rest.as_slice()) {
            ("pair", code) if !paired || code.is_empty() || codes::is_one(&code.concat()) => {
                Some(Command::Pair(code.join(" ")))
            }
            ("unpair", []) => Some(Command::Unpair),
            ("help", []) => Some(Command::Help),
            ("new" | "stop" | "bots" | "usage", []) => Command::of_the_bots(name, &rest),
            ("bot", [number]) if number.parse::<usize>().is_ok() => {
                Command::of_the_bots(name, &rest)
            }
            _ => None,
        }
    }
}

/// What a command came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// Nothing is said, and nothing was done.
    Nothing,
    Paired(String),
    /// Why a code paired nobody.
    Refused(&'static str),
    HowToPair,
    /// A code sent where others can read it, which ends it.
    Burnt,
    /// A command that only a private chat takes.
    PrivateOnly,
    Unpaired,
    NotPaired,
    NotUnpaired,
    /// Why no bot answers: nobody is signed in, or the app is paused.
    NotNow(String),
    NewChat(String),
    Stopped,
    NothingRuns,
    PickOne(Vec<Choice>),
    TalksTo(String),
    NoBot(usize),
    BotGone,
    /// This week's usage, or why it is not told.
    Usage(String),
    NotRead,
    /// What Slack and Discord answer "help" with; the bots of Telegram and
    /// WhatsApp have a help of their own.
    Help,
}

/// Do what `account` asks, in a chat of its own with the bot (`private`) or
/// where others read along.
pub(crate) async fn run(
    app: &Arc<AppState>,
    account: &Account,
    private: bool,
    command: Command,
) -> Said {
    match command {
        // SECURITY: a code is what pairs an account with every bot of the
        // trader's. Sent where others can read it, it pairs nobody, and it
        // ends there and then.
        Command::Pair(typed) if !private => {
            if app.agent.chat_apps().codes().burn(&typed) {
                Said::Burnt
            } else {
                Said::PrivateOnly
            }
        }
        Command::Pair(typed) if typed.trim().is_empty() => Said::HowToPair,
        Command::Pair(typed) => match pairing::pair(app, account.clone(), &typed).await {
            Ok(user) => Said::Paired(user),
            Err(why) => Said::Refused(why),
        },
        Command::Unpair => match pairing::unpair_account(app, account.clone()).await {
            Ok(true) => Said::Unpaired,
            Ok(false) => Said::NotPaired,
            Err(e) => {
                tracing::error!("A {} account was not unpaired: {}", account.app.label(), e);
                Said::NotUnpaired
            }
        },
        of_the_bots => match with_the_bots(app, account, of_the_bots).await {
            Ok(said) => said,
            Err(e) => {
                let name = account.app.label();
                tracing::error!("A command from {} was not answered: {}", name, e);
                Said::NotRead
            }
        },
    }
}

/// The commands that need a paired account whose bots answer.
async fn with_the_bots(
    app: &Arc<AppState>,
    account: &Account,
    command: Command,
) -> Result<Said, AppError> {
    let pairing = match bridge::reached(app, account).await? {
        Reached::Nobody => return Ok(Said::Nothing),
        Reached::SignedOut => {
            let line = bridge::signed_out(app, account);
            return Ok(line.map_or(Said::Nothing, |line| Said::NotNow(line.into())));
        }
        Reached::Paused(pairing) => {
            return Ok(Said::NotNow(bridge::paused_here(app, &pairing).await));
        }
        Reached::Bots(pairing, _) => pairing,
    };
    let chosen = match command {
        Command::Stop if bridge::stop(app, &pairing) => return Ok(Said::Stopped),
        Command::Stop => return Ok(Said::NothingRuns),
        Command::Help => return Ok(Said::Help),
        Command::Usage => {
            let week = usage::text::of_week(app, 0).await;
            return Ok(Said::Usage(week.unwrap_or_else(String::from)));
        }
        Command::New => {
            let bot = bots::talk_to(app, &pairing, pairing.bot).await?;
            return Ok(bot.map_or(Said::BotGone, Said::NewChat));
        }
        Command::Bot(number) => {
            let choices = bots::choices(app, &pairing.user).await?;
            match number.checked_sub(1).and_then(|i| choices.get(i)) {
                Some(choice) => choice.bot,
                None => return Ok(Said::NoBot(number)),
            }
        }
        Command::TalkTo(named) => match of_ref(&named) {
            Ok(bot) => bot,
            Err(_) => return Ok(Said::BotGone),
        },
        _ => return Ok(Said::PickOne(bots::choices(app, &pairing.user).await?)),
    };
    let bot = bots::talk_to(app, &pairing, chosen).await?;
    Ok(bot.map_or(Said::BotGone, Said::TalksTo))
}

/// What the commands of `app` begin with.
pub(super) fn slash(app: ChannelName) -> &'static str {
    match app {
        ChannelName::Telegram | ChannelName::WhatsApp => "/",
        _ => "",
    }
}

impl Said {
    /// The bots to pick from, as many as are shown as buttons.
    pub(crate) fn choices(&self) -> &[Choice] {
        match self {
            Said::PickOne(choices) => &choices[..choices.len().min(MOST_BUTTONS)],
            _ => &[],
        }
    }

    /// The reply, in the words of `app`.
    pub(crate) fn text(&self, app: ChannelName) -> String {
        let telegram = app == ChannelName::Telegram;
        match self {
            Said::Nothing => String::new(),
            Said::Paired(user) => {
                let end = if telegram {
                    "/unpair ends the pairing."
                } else {
                    "Send unpair to end the pairing."
                };
                format!(
                    "Paired with OpenAlgo as {user}. Messages you send here go to your bots. {end}"
                )
            }
            Said::Refused(why) => why.to_string(),
            Said::HowToPair if telegram => "Send /pair and the code from OpenAlgo (Agent, \
                Settings, Chat apps), such as /pair ABCD-EFGH-JKMN."
                .into(),
            Said::HowToPair => "Send pair and the code from OpenAlgo (Agent, Settings, Chat \
                apps), such as pair ABCD-EFGH-JKMN, in a direct message with this bot."
                .into(),
            Said::Burnt => "That code was sent where others can read it, so it no longer works. \
                Make a new one in OpenAlgo and send it in a direct message with this bot."
                .into(),
            Said::PrivateOnly if telegram => {
                "Pair in a private chat with this bot, not in a group.".into()
            }
            Said::PrivateOnly => "Pair in a direct message with this bot, not in a channel.".into(),
            Said::Unpaired => "Unpaired. This account no longer reaches your bots.".into(),
            Said::NotPaired if telegram => "This account is not paired.".into(),
            Said::NotPaired => {
                "This account is not paired in this chat. Send help to see how to pair.".into()
            }
            Said::NotUnpaired => {
                "OpenAlgo could not unpair this account. Try again in a moment.".into()
            }
            Said::NotNow(words) | Said::Usage(words) => words.clone(),
            Said::NewChat(bot) => format!("Your next message starts a new chat with {bot}."),
            Said::Stopped => "Stopped.".into(),
            Said::NothingRuns => "Nothing is running.".into(),
            Said::PickOne(choices) => pick_one(choices, app),
            Said::TalksTo(bot) => {
                format!("Now talking to {bot}. Your next message starts a new chat with it.")
            }
            Said::NoBot(number) => {
                format!(
                    "There is no bot {number}. Send {}bots for the list.",
                    slash(app)
                )
            }
            Said::BotGone => {
                let slash = slash(app);
                format!("That bot is not there any more. Send {slash}bots to pick again.")
            }
            Said::NotRead => "OpenAlgo could not read this pairing. Try again in a moment.".into(),
            Said::Help => "Commands: pair CODE pairs this account with OpenAlgo; new starts a new \
                chat; stop stops the answer running; bots lists your bots and bot N picks one; \
                usage shows this week's agent usage; unpair ends the pairing. Anything else you send goes to your bot."
                .into(),
        }
    }
}

/// The bots to pick from. Telegram shows them as buttons, and lists them only
/// when there are more than it shows; the other apps list them always, and
/// WhatsApp has no buttons at all.
fn pick_one(choices: &[Choice], app: ChannelName) -> String {
    let ask = "Which bot do you want to talk to? Your next message starts a new chat with it.";
    let more = choices.len() > MOST_BUTTONS;
    if app == ChannelName::Telegram && !more {
        return ask.into();
    }
    let named = choices.iter().enumerate();
    let list: Vec<String> = named
        .map(|(i, choice)| format!("{}. {}", i + 1, choice.name))
        .collect();
    let list = list.join("\n");
    if app == ChannelName::WhatsApp {
        return format!(
            "{list}\n\nSend /bot and a number to talk to that bot. Your next message starts a \
             new chat with it."
        );
    }
    let bot = format!("{}bot", slash(app));
    let typed =
        format!("\n\nSend {bot} and a number to pick one not shown as a button, such as {bot} 2.");
    format!("{ask}\n\n{list}{}", if more { &typed } else { "" })
}
