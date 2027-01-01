//! Slack's Web API, asked with one of the trader's own tokens.

use crate::agent::chat_apps::connect::saved::{Identity, Tokens};
use crate::agent::chat_apps::connect::{Live, Outside};
use crate::security::Secret;
use crate::state::AppState;
use serde_json::{json, Value};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);

pub(super) const APP_TOKEN_REFUSED: &str = "Slack did not accept the app-level token. Make a new \
     one under Basic Information, App-Level Tokens, with the connections:write scope, and turn on \
     Socket Mode.";
const BOT_TOKEN_REFUSED: &str = "Slack did not accept the bot token. Install the app to your \
     workspace, then copy the Bot User OAuth Token from OAuth and Permissions.";
const NOT_REACHED: &str =
    "OpenAlgo could not reach Slack. Check your internet connection and try again.";

/// Why Slack did not do what it was asked.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NotDone {
    /// Slack's own word for it, such as `invalid_auth`.
    Refused(String),
    /// It asks for a pause.
    Later(Duration),
    NotReached(&'static str),
}

impl NotDone {
    pub(super) fn pause(&self) -> Option<Duration> {
        match self {
            NotDone::Later(pause) => Some(*pause),
            _ => None,
        }
    }
}

impl fmt::Display for NotDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotDone::Refused(why) => write!(f, "{why}"),
            NotDone::Later(pause) => write!(f, "it asks for {} s", pause.as_secs()),
            NotDone::NotReached(why) => write!(f, "{why}"),
        }
    }
}

/// Slack's word for why it refused: one word, whatever it sent.
fn word(error: &str) -> String {
    let is_one = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    error.chars().filter(is_one).take(60).collect()
}

/// Send `request` with `token`, and read Slack's answer.
///
/// SECURITY: the token is in a header, never in an address or a body. What
/// went wrong is told in words of OpenAlgo's own, never with the address.
async fn ask(request: reqwest::RequestBuilder, token: &Secret) -> Result<Value, NotDone> {
    let request = request.timeout(TIMEOUT).bearer_auth(token.expose());
    let reply = request.send().await;
    let reply = reply.map_err(|_| NotDone::NotReached("it could not be reached"))?;
    if reply.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let header = reply.headers().get(reqwest::header::RETRY_AFTER);
        let pause = header.and_then(|v| v.to_str().ok()?.trim().parse().ok());
        return Err(NotDone::Later(Duration::from_secs(pause.unwrap_or(1))));
    }
    if !reply.status().is_success() {
        return Err(NotDone::NotReached("it could not answer"));
    }
    let answer: Result<Value, _> = reply.json().await;
    let answer = answer.map_err(|_| NotDone::NotReached("its answer could not be read"))?;
    if answer["ok"] == true {
        return Ok(answer);
    }
    let why = answer["error"].as_str().unwrap_or("no_reason_given");
    Err(NotDone::Refused(word(why)))
}

pub(super) struct Api {
    http: reqwest::Client,
    base: String,
    token: Secret,
}

impl Api {
    /// As the bot of a connection.
    pub(super) fn new(app: &AppState, live: &Live) -> Api {
        let outside = app.agent.chat_apps().connections().outside();
        Api::with(app.http.clone(), &outside, live.tokens.bot.clone())
    }

    pub(super) fn with(http: reqwest::Client, outside: &Outside, token: Secret) -> Api {
        Api {
            http,
            base: outside.slack_api.clone(),
            token,
        }
    }

    pub(super) async fn call(&self, method: &str, body: &Value) -> Result<Value, NotDone> {
        let request = self.http.post(format!("{}/{}", self.base, method));
        ask(request.json(body), &self.token).await
    }

    /// A method that reads no JSON.
    async fn call_form(&self, method: &str, form: &[(&str, &str)]) -> Result<Value, NotDone> {
        let request = self.http.post(format!("{}/{}", self.base, method));
        ask(request.form(form), &self.token).await
    }
}

/// Whose bot `tokens` are, once Slack took both; else what to do about it.
pub(in crate::agent::chat_apps) async fn whose(
    app: &Arc<AppState>,
    tokens: &Tokens,
) -> Result<Identity, &'static str> {
    let outside = app.agent.chat_apps().connections().outside();
    let with = |token: &Secret| Api::with(app.http.clone(), &outside, token.clone());
    let refused = |why: NotDone, token: &'static str| match why {
        NotDone::Refused(_) => token,
        _ => NOT_REACHED,
    };
    let bot = with(&tokens.bot).call("auth.test", &json!({})).await;
    let bot = bot.map_err(|e| refused(e, BOT_TOKEN_REFUSED))?;
    let socket = with(&tokens.app)
        .call("apps.connections.open", &json!({}))
        .await;
    socket.map_err(|e| refused(e, APP_TOKEN_REFUSED))?;
    let of = |field: &str| bot[field].as_str().unwrap_or_default().to_string();
    let whose = Identity {
        bot_user_id: of("user_id"),
        bot_name: of("user"),
        team_id: of("team_id"),
        workspace: of("team"),
        ..Identity::default()
    };
    // Without them nobody could be told from anybody else.
    if whose.bot_user_id.is_empty() || whose.team_id.is_empty() {
        return Err(BOT_TOKEN_REFUSED);
    }
    Ok(whose)
}

/// The member's name for the settings page; their id where Slack does not say
/// (the app may lack the scope for it).
pub(in crate::agent::chat_apps) async fn name_of(
    app: &Arc<AppState>,
    live: &Live,
    user: &str,
) -> String {
    let slack = Api::new(app, live);
    let found = slack.call_form("users.info", &[("user", user)]).await;
    let found = found.unwrap_or_default();
    let names = [
        "/user/profile/display_name",
        "/user/profile/real_name",
        "/user/name",
    ];
    let mut names = names.iter().filter_map(|at| found.pointer(at)?.as_str());
    let name = names.find(|name| !name.is_empty());
    name.map_or_else(|| user.to_string(), |name| format!("@{name}"))
}
