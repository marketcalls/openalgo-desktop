//! Discord's Gateway (the web's `services/agent/discord_gateway.py`). It says
//! how often it wants a heartbeat, the bot says who it is and what it wants to
//! be sent, and everything arrives after that. When it asks for a new
//! connection, or the session is no longer valid, one is opened and nothing is
//! resumed.

use super::api::{Api, TOKEN_REFUSED};
use super::arriving;
use crate::agent::chat_apps::connect::line::{Ended, Line};
use crate::agent::chat_apps::connect::saved::Identity;
use crate::agent::chat_apps::connect::{Live, Session};
use crate::state::AppState;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{interval_at, Instant};

/// What a frame is, by Discord's own numbers.
const DISPATCH: u64 = 0;
const HEARTBEAT: u64 = 1;
const IDENTIFY: u64 = 2;
const RECONNECT: u64 = 7;
const INVALID_SESSION: u64 = 9;
const HELLO: u64 = 10;
const HEARTBEAT_TAKEN: u64 = 11;

/// What the bot asks to be sent: direct messages, and only with a channel
/// picked the messages of its servers and their words, for which the trader
/// turns on Message Content.
const SERVER_MESSAGES: u64 = 1 << 9;
const DIRECT_MESSAGES: u64 = 1 << 12;
const MESSAGE_CONTENT: u64 = 1 << 15;

const TOKEN_CLOSE: u16 = 4004;
const INTENTS_REFUSED: &str = "Discord refused the Message Content intent. Turn it on for the bot \
     on the Bot page of your application in the Discord Developer Portal, or clear the channel \
     here.";

/// Where a command is offered: in a server, and in a direct message with the
/// bot.
const IN_A_SERVER: u8 = 0;
const WITH_THE_BOT: u8 = 1;

fn wanted(whose: &Identity) -> u64 {
    match whose.channel_id.is_empty() {
        true => DIRECT_MESSAGES,
        false => DIRECT_MESSAGES | SERVER_MESSAGES | MESSAGE_CONTENT,
    }
}

/// The commands of the bot, as Discord offers them. A code is typed in a direct
/// message only, so "pair" is offered nowhere else.
fn commands() -> Value {
    let one = |name: &str, what: &str, options: Value| {
        let places = match name {
            "pair" => vec![WITH_THE_BOT],
            _ => vec![IN_A_SERVER, WITH_THE_BOT],
        };
        json!({
            "name": name,
            "description": what,
            "options": options,
            "contexts": places,
            "integration_types": [0],
        })
    };
    let number = json!([{
        "type": 4,
        "name": "number",
        "description": "The bot's number in /bots",
        "required": true,
        "min_value": 1,
    }]);
    let code = json!([{
        "type": 3,
        "name": "code",
        "description": "The code from OpenAlgo, Agent settings, Chat apps",
        "required": true,
        "max_length": 40,
    }]);
    json!([
        one("new", "Start a new chat with your bot", json!([])),
        one("stop", "Stop the answer running", json!([])),
        one("bots", "Pick the bot to talk to", json!([])),
        one("bot", "Talk to a bot by its number in /bots", number),
        one("usage", "This week's agent usage", json!([])),
        one(
            "pair",
            "Pair with OpenAlgo, in a direct message with this bot",
            code
        ),
        one("unpair", "End the pairing with OpenAlgo", json!([])),
        one("help", "How to talk to your bots here", json!([])),
    ])
}

/// Offer the commands, once since OpenAlgo started.
async fn register(app: Arc<AppState>, live: Arc<Live>) {
    let connections = app.agent.chat_apps().connections();
    let application = live.whose.application_id.clone();
    if !connections.to_register(&application) {
        return;
    }
    let to = format!("/applications/{application}/commands");
    match Api::new(&app, &live).put(&to, &commands()).await {
        Ok(()) => connections.done(application),
        Err(e) => tracing::warn!("Discord did not take the bot's commands: {}", e),
    }
}

pub(in crate::agent::chat_apps) async fn open(session: &Session) -> Result<Line, Ended> {
    Line::open(&session.outside.discord_gateway).await
}

/// Answer what arrives until the connection ends.
pub(in crate::agent::chat_apps) async fn follow(session: &Session, line: &mut Line) -> Ended {
    let Err(ended) = serve(session, line).await;
    match ended {
        Ended::Closed(Some(TOKEN_CLOSE)) => Ended::Refused(TOKEN_REFUSED),
        Ended::Closed(Some(4013 | 4014)) => Ended::Refused(INTENTS_REFUSED),
        other => other,
    }
}

async fn serve(session: &Session, line: &mut Line) -> Result<Infallible, Ended> {
    let hello = line.next().await?;
    let every = hello
        .pointer("/d/heartbeat_interval")
        .and_then(Value::as_u64);
    let every = every.filter(|ms| hello["op"] == HELLO && *ms > 0);
    let every = every.ok_or(Ended::Lost("Discord did not say hello"))?;
    let live = &session.live;
    let who = json!({"op": IDENTIFY, "d": {
        "token": live.tokens.bot.expose(),
        "intents": wanted(&live.whose),
        "properties": {"os": std::env::consts::OS, "browser": "openalgo", "device": "openalgo"},
    }});
    line.send(&who).await?;
    let every = Duration::from_millis(every);
    let mut beat = interval_at(Instant::now() + every, every);
    // The number of the newest event, and whether the last heartbeat was taken.
    let (mut newest, mut taken) = (Value::Null, true);
    loop {
        let frame = tokio::select! {
            frame = line.next() => frame?,
            _ = beat.tick() => {
                if !std::mem::take(&mut taken) {
                    return Err(Ended::Lost("Discord did not take a heartbeat"));
                }
                line.send(&json!({"op": HEARTBEAT, "d": newest})).await?;
                continue;
            }
        };
        if frame["s"].is_u64() {
            newest = frame["s"].clone();
        }
        match frame["op"].as_u64() {
            Some(HEARTBEAT) => line.send(&json!({"op": HEARTBEAT, "d": newest})).await?,
            Some(HEARTBEAT_TAKEN) => taken = true,
            Some(RECONNECT | INVALID_SESSION) => return Err(Ended::Asked),
            Some(DISPATCH) => dispatch(session, frame),
            _ => {}
        }
    }
}

/// Hand on an event the first time it comes.
fn dispatch(session: &Session, mut frame: Value) {
    let what = frame["d"].take();
    let is_new = |what: &Value| what["id"].as_str().is_some_and(|id| session.first_time(id));
    match frame["t"].as_str() {
        Some("READY") => {
            session.connected();
            session.apart(register);
        }
        Some("MESSAGE_CREATE") if is_new(&what) => {
            session.hand(move |app, live| arriving::message(app, live, what));
        }
        // Discord wants an answer within three seconds, whatever else waits.
        Some("INTERACTION_CREATE") if is_new(&what) => {
            session.apart(move |app, live| arriving::interaction(app, live, what));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web's `test_intents_ask_for_message_content_only_with_a_channel`.
    #[test]
    fn the_words_of_a_server_are_asked_for_only_with_a_channel() {
        let mut whose = Identity::default();
        assert_eq!(wanted(&whose), 1 << 12);
        whose.channel_id = "123456789012345678".into();
        assert_eq!(wanted(&whose), (1 << 12) | (1 << 9) | (1 << 15));
    }

    #[test]
    fn a_code_is_asked_for_in_a_direct_message_only() {
        let commands = commands();
        for command in commands.as_array().unwrap() {
            let only_there = command["contexts"] == json!([1]);
            assert_eq!(only_there, command["name"] == "pair", "{}", command);
        }
    }
}
