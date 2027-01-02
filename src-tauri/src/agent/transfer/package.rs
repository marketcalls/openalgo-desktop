//! What an agent file holds once it is read and checked: the one shape every
//! kind of file becomes (the web's `transfer/package.py`).
//!
//! An OpenAlgo export, an older one-bot file, another assistant's reply and a
//! folder of Agent Skills are each read into a [`Package`], so the review and
//! the import see one shape whatever came in. Every text in it is masked and
//! has passed the rule the same thing made here keeps.

use crate::agent::bots::service::MAX_BOTS as BOTS_A_TRADER_MAKES;
use crate::agent::routines::store::{Fields, Trigger, PER_BOT};
use crate::agent::skills::uploads::Pack;
use crate::agent::unattended::TurnOrigin;
use crate::agent::watches::level::Level;
use crate::agent::watches::store::PER_BOT as WATCHES_PER_BOT;
use crate::error::AppError;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

pub const FORMAT: &str = "openalgo.agent";
pub const VERSION: i64 = 1;
/// The built-in bot's name in a file.
pub const BUILTIN_KEY: &str = "builtin";

/// The most of each thing a file holds; an export writes no more. A file
/// holds the built-in bot beside the most bots a trader may make.
pub const MAX_BOTS: usize = BOTS_A_TRADER_MAKES as usize + 1;
pub const MAX_HISTORY: usize = 200;
pub const MAX_CALLS: usize = 20_000;
pub const MAX_CHATS: usize = 2_000;
pub const MAX_MESSAGES: usize = 100_000;
pub const MAX_MESSAGE_CHARS: usize = 200_000;
pub const MAX_ROUTINES: usize = PER_BOT as usize;
pub const MAX_WATCHES: usize = WATCHES_PER_BOT as usize;
pub const MAX_ARCHIVE_LINES: usize = 5_000;
pub const MAX_CONNECTORS: usize = 100;
pub const MAX_PACKS: usize = 100;
pub const MAX_SETTINGS: usize = 100;

/// Why a file is not imported or written.
#[derive(Debug)]
pub enum Stop {
    /// The sentence the trader reads.
    Refused(String),
    Failed(AppError),
}

pub type Checked<T> = Result<T, Stop>;

impl Stop {
    pub fn refused(why: impl Into<String>) -> Stop {
        Stop::Refused(why.into())
    }
}

impl From<AppError> for Stop {
    fn from(error: AppError) -> Stop {
        Stop::Failed(error)
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(error: rusqlite::Error) -> Stop {
        Stop::Failed(error.into())
    }
}

/// What kind of file came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    OpenAlgo,
    BotFile,
    Assistant,
    Skills,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::OpenAlgo => "openalgo",
            Kind::BotFile => "bot_file",
            Kind::Assistant => "assistant",
            Kind::Skills => "skills",
        }
    }
}

/// One row of a learned skill's history.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillChange {
    pub at: DateTime<Utc>,
    pub actor: String,
    pub summary: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A learned skill and its history, the oldest change first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LearnedSkill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub history: Vec<SkillChange>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: &'static str,
    pub content: String,
    /// What wrote it where the trader did not.
    pub origin: Option<TurnOrigin>,
    /// The automation whose report it is, where no model said it there.
    pub report: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The steps of an answer, as the page draws them.
    pub tools: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub title: Option<String>,
    pub created_at: DateTime<Utc>,
    pub messages: Vec<Message>,
}

/// One line of a bot's journal: a call that changed something, and how it
/// ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub at: DateTime<Utc>,
    pub tool: String,
    pub line: String,
    pub outcome: String,
    /// Whether it ran in the sandbox (`paper` on the wire).
    pub sandbox: Option<bool>,
    pub order_ids: Vec<String>,
    pub chat: Option<String>,
}

/// An automation as it is stored: off, and with nothing in it that lets it
/// act once it is on but what the trader turns on themselves.
#[derive(Debug, Clone, PartialEq)]
pub struct Automation {
    pub trigger: Trigger,
    pub fields: Fields,
    /// What it lost on the way, each in a sentence.
    pub said: Vec<String>,
}

/// A watch for a price, which comes in paused.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceWatch {
    pub symbol: String,
    pub exchange: String,
    pub level: Level,
    pub note: String,
    pub expires_at: DateTime<Utc>,
}

/// What a bot is in a file, each field as a request that makes a bot names
/// it: checked by `bots::checks` when it is made.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub name: String,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub color: Option<String>,
    pub face_color: Option<String>,
    pub shape: Option<String>,
    /// None is every one.
    pub toolkits: Option<Vec<String>>,
    /// None is every one, by its key in the file.
    pub connectors: Option<Vec<String>>,
}

/// One bot of a file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bot {
    /// Its name in the file: [`BUILTIN_KEY`] or `bot-<n>`.
    pub key: String,
    /// Whether it was the built-in bot there.
    pub builtin: bool,
    pub profile: Profile,
    /// Its switches as the file has them: data for the review, and an import
    /// never applies them.
    pub switches: Map<String, Value>,
    /// Lines for its notes.
    pub notes: Vec<String>,
    /// Lines for its archive, which only a memory search reads.
    pub archive: Vec<String>,
    pub skills: Vec<LearnedSkill>,
    pub automations: Vec<Automation>,
    pub watches: Vec<PriceWatch>,
    pub calls: Vec<Call>,
    pub chats: Vec<Chat>,
    /// What of it cannot come, each in a sentence.
    pub left_out: Vec<String>,
}

/// A connector as the file lists it: never a key, a sign-in or a test.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Connector {
    pub key: String,
    /// Whether the trader added it; every other one comes with OpenAlgo.
    pub custom: bool,
    pub module_slug: Option<String>,
    pub title: String,
    pub url: String,
    pub description: String,
    pub use_for: String,
    /// It signed in with headers, which did not come.
    pub signs_in: bool,
    /// Its address came with parts taken out.
    pub address_hidden: bool,
}

/// Everything a file brings, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub kind: Kind,
    /// What the review calls where it came from.
    pub label: String,
    /// Of the upload, which finds an earlier import of it.
    pub sha256: String,
    pub bots: Vec<Bot>,
    pub packs: Vec<Pack>,
    pub connectors: Vec<Connector>,
    /// The Agent's settings, as data the review offers.
    pub settings: Map<String, Value>,
    pub exported_at: Option<String>,
    pub openalgo_version: Option<String>,
    /// What of the file cannot come, each in a sentence.
    pub left_out: Vec<String>,
}
