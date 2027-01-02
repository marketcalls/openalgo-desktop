//! What to do with a message that is sent while its chat answers (the web's
//! `services/agent/follow_ups.py`), and which waiting messages are asked
//! together. Nothing here reads or writes.

use super::store::Waiting;
use crate::agent::chat::request::MAX_MESSAGE_CHARS;
use crate::agent::chat::Refusal;
use crate::agent::contract::tool::Surface;
use crate::agent::run::steering::Switches;
use serde_json::{Map, Value};

/// What the trader chose for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUp {
    /// Into the running answer.
    Steer,
    /// A turn of its own once the answer ends.
    Queue,
    /// Stop the answer, then ask it.
    Restart,
}

impl FollowUp {
    pub fn parse(raw: Option<&Value>, usual: FollowUp) -> Result<FollowUp, Refusal> {
        match raw {
            None | Some(Value::Null) => Some(usual),
            Some(Value::String(s)) if s.is_empty() => Some(usual),
            Some(Value::String(s)) => FollowUp::named(s),
            Some(_) => None,
        }
        .ok_or_else(|| Refusal::bad_request("follow_up must be one of: steer, queue, restart"))
    }

    pub fn named(name: &str) -> Option<FollowUp> {
        match name {
            "steer" => Some(FollowUp::Steer),
            "queue" => Some(FollowUp::Queue),
            "restart" => Some(FollowUp::Restart),
            _ => None,
        }
    }
}

/// Why a message sent into the answer waits instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The answer cannot take its files.
    Files,
    /// The chat waits for the trader at a card, an approval or a question,
    /// which a message never answers for them.
    Person,
    /// It stopped the answer, and goes first.
    Restart,
    /// It was sent with Trading or Web search set otherwise than the
    /// answer's, so it needs an answer of its own.
    Switches,
    /// It was sent beside the chart into an answer begun on the Agent page,
    /// or the other way round, so it needs an answer of its own page.
    Page,
}

impl Hold {
    pub fn as_str(self) -> &'static str {
        match self {
            Hold::Files => "files",
            Hold::Person => "person",
            Hold::Restart => "restart",
            Hold::Switches => "switches",
            Hold::Page => "page",
        }
    }
}

/// What the chat is doing when a message comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    /// Nothing runs and nothing waits for the trader.
    Free,
    /// Nothing runs, and a card waits for the trader.
    WaitsForTrader,
    /// An answer runs; its switches while it takes messages.
    Answering(Option<Switches>),
}

/// What to do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Steer,
    Wait(Option<Hold>),
}

/// The one decision, whoever asks: the composer, a waiting message's own
/// button, a second tab. An old page gets the same answer as a new one.
pub fn admit(choice: FollowUp, now: Situation, messages: &[Waiting]) -> Admission {
    let running = match (now, choice) {
        (Situation::WaitsForTrader, _) => return Admission::Wait(Some(Hold::Person)),
        (Situation::Answering(_), FollowUp::Restart) => {
            return Admission::Wait(Some(Hold::Restart))
        }
        (Situation::Answering(Some(switches)), FollowUp::Steer) => switches,
        _ => return Admission::Wait(None),
    };
    if messages.iter().any(|m| !m.files.is_empty()) {
        return Admission::Wait(Some(Hold::Files));
    }
    let sent_with = || messages.iter().map(|m| switches_of(&m.options));
    if sent_with().any(|s| s.beside_chart != running.beside_chart) {
        return Admission::Wait(Some(Hold::Page));
    }
    if sent_with().any(|s| s != running) {
        return Admission::Wait(Some(Hold::Switches));
    }
    Admission::Steer
}

fn switches_of(options: &Map<String, Value>) -> Switches {
    use crate::agent::chat::request::{surface_of, trading_asked, web_search_of};
    Switches {
        trading: trading_asked(options),
        web_search: web_search_of(options),
        beside_chart: surface_of(options).is_ok_and(|s| s == Surface::Chart),
    }
}

/// How far apart two messages may be sent and still be asked as one (the
/// web's `QUEUE_COALESCE_SECONDS`).
const TOGETHER_WITHIN_SECONDS: i64 = 120;

/// The options field that holds the chart beside the message.
pub const CHART: &str = "chart_context";

/// What of a chart makes it another one (the web's `_CHART_IDENTITY`).
const CHART_IDENTITY: [&str; 3] = ["symbol", "exchange", "interval"];

/// What two messages must share to be asked as one; none for a message with
/// files, which is asked alone.
fn sent_alike(m: &Waiting) -> Option<Map<String, Value>> {
    if !m.files.is_empty() {
        return None;
    }
    let mut options = m.options.clone();
    if let Some(Value::Object(chart)) = options.remove(CHART) {
        for field in CHART_IDENTITY {
            let seen = chart.get(field).cloned().unwrap_or(Value::Null);
            options.insert(format!("chart {}", field), seen);
        }
    }
    Some(options)
}

/// The messages that are asked next, as one question (the web's
/// `take_queued_group`): the ones that stopped the answer, else the oldest
/// and the ones sent soon after it with the same switches. They stay within
/// the length of one message.
pub fn next_question(waiting: &[Waiting]) -> Vec<Waiting> {
    let stopped: Vec<&Waiting> = waiting
        .iter()
        .filter(|m| m.held.as_deref() == Some(Hold::Restart.as_str()))
        .collect();
    let together = !stopped.is_empty();
    let rows = if together {
        stopped
    } else {
        waiting.iter().collect()
    };
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let alike = sent_alike(first);
    let mut length = first.content.chars().count();
    let mut group = vec![(*first).clone()];
    for m in &rows[1..] {
        let longer = length + 2 + m.content.chars().count();
        if longer > MAX_MESSAGE_CHARS {
            break;
        }
        let same = alike.is_some() && sent_alike(m) == alike;
        let near = together || group.last().is_some_and(|before| soon_after(before, m));
        if same && near {
            group.push((*m).clone());
            length = longer;
        } else if !together {
            break;
        }
    }
    group
}

fn soon_after(before: &Waiting, m: &Waiting) -> bool {
    match (before.sent_at(), m.sent_at()) {
        (Some(a), Some(b)) => (0..=TOGETHER_WITHIN_SECONDS).contains(&(b - a).num_seconds()),
        _ => false,
    }
}

/// The one message several make when they are sent together.
pub fn as_one(messages: &[Waiting]) -> String {
    messages
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The chart the newest of them was sent beside.
pub fn newest_chart(messages: &[Waiting]) -> Option<&Value> {
    messages
        .iter()
        .rev()
        .filter_map(|m| m.options.get(CHART))
        .find(|chart| chart.is_object())
}
