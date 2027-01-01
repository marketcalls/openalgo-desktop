//! Slack's Socket Mode (the web's `services/agent/slack_socket.py`). The
//! app-level token asks Slack for the address of a socket, and everything
//! arrives over that in envelopes, each of which Slack wants acknowledged
//! within three seconds: it is, before anything is read of it.

use super::api::{Api, NotDone, APP_TOKEN_REFUSED};
use super::arriving;
use crate::agent::chat_apps::connect::line::{Ended, Line};
use crate::agent::chat_apps::connect::{Outside, Session};
use serde_json::{json, Value};

/// What Slack says of a token that no later try makes right.
const REFUSALS: [&str; 5] = [
    "invalid_auth",
    "not_authed",
    "account_inactive",
    "token_revoked",
    "not_allowed_token_type",
];

/// The address of a socket, where it is one of Slack's own.
fn socket_of<'a>(answer: &'a Value, outside: &Outside) -> Option<&'a str> {
    let address = answer["url"].as_str()?;
    let url = url::Url::parse(address).ok()?;
    let (scheme, hosts) = outside.slack_socket;
    let host = url.host_str()?;
    let is_of = |of: &str| host == of || host.strip_suffix(of).is_some_and(|h| h.ends_with('.'));
    (url.scheme() == scheme && hosts.iter().any(|of| is_of(of))).then_some(address)
}

pub(in crate::agent::chat_apps) async fn open(session: &Session) -> Result<Line, Ended> {
    let token = session.live.tokens.app.clone();
    let api = Api::with(session.http.clone(), &session.outside, token);
    let answer = match api.call("apps.connections.open", &json!({})).await {
        Ok(answer) => answer,
        Err(NotDone::Refused(why)) if REFUSALS.contains(&why.as_str()) => {
            return Err(Ended::Refused(APP_TOKEN_REFUSED));
        }
        Err(why) => {
            tracing::debug!("Slack gave no socket: {}", why);
            return Err(Ended::Lost("Slack gave no socket"));
        }
    };
    let address = socket_of(&answer, &session.outside);
    Line::open(address.ok_or(Ended::Lost("Slack gave no socket of its own"))?).await
}

/// Answer what arrives until the connection ends.
pub(in crate::agent::chat_apps) async fn follow(session: &Session, line: &mut Line) -> Ended {
    loop {
        if let Err(ended) = next(session, line).await {
            return ended;
        }
    }
}

async fn next(session: &Session, line: &mut Line) -> Result<(), Ended> {
    let mut envelope = line.next().await?;
    match envelope["type"].as_str() {
        Some("hello") => {
            session.connected();
            return Ok(());
        }
        Some("disconnect") => return Err(Ended::Asked),
        _ => {}
    }
    let Some(id) = envelope["envelope_id"].as_str().map(String::from) else {
        return Ok(());
    };
    // One that Slack did not hear of comes again, so it is not read before.
    line.send(&json!({"envelope_id": id})).await?;
    let payload = envelope["payload"].take();
    match envelope["type"].as_str() {
        Some("events_api") => {
            let event = payload["event_id"].as_str().map(String::from);
            let event = event.unwrap_or(id);
            if session.first_time(&event) {
                session.hand(move |app, live| arriving::message(app, live, payload, event));
            }
        }
        Some("interactive") if session.first_time(&id) => {
            session.apart(move |app, live| arriving::pressed(app, live, payload));
        }
        Some("slash_commands") if session.first_time(&id) => {
            session.hand(move |app, live| arriving::command(app, live, payload));
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_is_one_of_slacks_own() {
        let of = |url: &str| socket_of(&json!({"url": url}), &Outside::default()).is_some();
        assert!(of("wss://wss-primary.slack.com/link/?ticket=1"));
        assert!(of("wss://cerberus-xxxx.lb.slack-msgs.com/link/?ticket=1"));
        for other in [
            "ws://wss-primary.slack.com/link",
            "https://slack.com/link",
            "wss://slack.com.example.com/link",
            "wss://notslack.com/link",
            "wss://example.com/?slack.com",
            "",
        ] {
            assert!(!of(other), "{}", other);
        }
    }
}
