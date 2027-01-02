//! Discord's HTTP API, asked as the trader's own bot.

use crate::agent::chat_apps::connect::saved::{is_discord_id, Identity, Tokens};
use crate::agent::chat_apps::connect::{Live, Outside};
use crate::agent::chat_apps::messenger::{Attached, FILE_TIMEOUT};
use crate::security::Secret;
use crate::state::AppState;
use reqwest::multipart::Form;
use reqwest::{Method, Response, StatusCode};
use serde_json::Value;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);

pub(super) const TOKEN_REFUSED: &str = "Discord did not accept the bot token. Copy it again from \
     the Bot page of your application in the Discord Developer Portal.";
const NOT_REACHED: &str =
    "OpenAlgo could not reach Discord. Check your internet connection and try again.";

/// Why Discord did not do what it was asked.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NotDone {
    Refused(u16),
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
            NotDone::Refused(status) => write!(f, "it answered {status}"),
            NotDone::Later(pause) => write!(f, "it asks for {} s", pause.as_secs()),
            NotDone::NotReached(why) => write!(f, "{why}"),
        }
    }
}

/// Send `request`; what went wrong is told without its address, which can hold
/// the token of an interaction.
async fn sent(request: reqwest::RequestBuilder) -> Result<Response, NotDone> {
    sent_within(TIMEOUT, request).await
}

async fn sent_within(
    timeout: Duration,
    request: reqwest::RequestBuilder,
) -> Result<Response, NotDone> {
    let reply = request.timeout(timeout).send().await;
    let reply = reply.map_err(|_| NotDone::NotReached("it could not be reached"))?;
    let status = reply.status();
    if status == StatusCode::TOO_MANY_REQUESTS {
        let header = reply.headers().get(reqwest::header::RETRY_AFTER);
        let pause = header.and_then(|v| v.to_str().ok()?.trim().parse::<f64>().ok());
        let pause = pause.and_then(|secs| Duration::try_from_secs_f64(secs).ok());
        return Err(NotDone::Later(pause.unwrap_or(Duration::from_secs(1))));
    }
    match status.is_success() {
        true => Ok(reply),
        false => Err(NotDone::Refused(status.as_u16())),
    }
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

    fn with(http: reqwest::Client, outside: &Outside, token: Secret) -> Api {
        Api {
            http,
            base: outside.discord_api.clone(),
            token,
        }
    }

    /// SECURITY: the token is in a header, never in an address or a body.
    fn ask(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let bot = format!("Bot {}", self.token.expose());
        self.http
            .request(method, format!("{}{}", self.base, path))
            .header(reqwest::header::AUTHORIZATION, bot)
    }

    async fn get(&self, path: &str) -> Result<Value, NotDone> {
        let reply = sent(self.ask(Method::GET, path)).await?;
        let read = reply.json().await;
        read.map_err(|_| NotDone::NotReached("its answer could not be read"))
    }

    pub(super) async fn post(&self, path: &str, body: &Value) -> Result<(), NotDone> {
        sent(self.ask(Method::POST, path).json(body)).await?;
        Ok(())
    }

    /// Post `message` with a file in it.
    pub(super) async fn post_file(
        &self,
        path: &str,
        message: &Value,
        file: &Attached,
    ) -> Result<(), NotDone> {
        let part = file.part();
        let part = part.ok_or(NotDone::NotReached("the file could not be read"))?;
        let form = Form::new().text("payload_json", message.to_string());
        let request = self.ask(Method::POST, path);
        let request = request.multipart(form.part("files[0]", part));
        sent_within(FILE_TIMEOUT, request).await?;
        Ok(())
    }

    pub(super) async fn put(&self, path: &str, body: &Value) -> Result<(), NotDone> {
        sent(self.ask(Method::PUT, path).json(body)).await?;
        Ok(())
    }

    /// Answer an interaction, whose own token is in `path`: the bot's is not
    /// asked for.
    pub(super) async fn answer(
        &self,
        method: Method,
        path: &str,
        body: &Value,
    ) -> Result<(), NotDone> {
        let to = format!("{}{}", self.base, path);
        sent(self.http.request(method, to).json(body)).await?;
        Ok(())
    }
}

/// Whose bot the token is, once Discord took it; else what to do about it.
pub(in crate::agent::chat_apps) async fn whose(
    app: &Arc<AppState>,
    tokens: &Tokens,
) -> Result<Identity, &'static str> {
    let outside = app.agent.chat_apps().connections().outside();
    let discord = Api::with(app.http.clone(), &outside, tokens.bot.clone());
    let refused = |why: NotDone| match why {
        NotDone::Refused(401 | 403) => TOKEN_REFUSED,
        _ => NOT_REACHED,
    };
    let bot = discord.get("/users/@me").await.map_err(refused)?;
    let of = discord.get("/applications/@me").await.map_err(refused)?;
    let text = |of: &Value, field: &str| of[field].as_str().unwrap_or_default().to_string();
    let whose = Identity {
        bot_user_id: text(&bot, "id"),
        bot_name: text(&bot, "username"),
        application_id: text(&of, "id"),
        ..Identity::default()
    };
    // Without them nobody could be told from anybody else.
    if !is_discord_id(&whose.bot_user_id) || !is_discord_id(&whose.application_id) {
        return Err(TOKEN_REFUSED);
    }
    Ok(whose)
}
