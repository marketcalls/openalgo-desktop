//! The program OpenAlgo signs in as at a service, and what it asks the
//! service's token address (the web's `_Client`, `_register` and
//! `_post_token`): one OpenAlgo registers for each sign-in (RFC 7591), or the
//! OAuth client the trader made there.

use super::discovery::{resource_for, Service, CLIENT_CREDENTIALS};
use super::reach::{Answer, Failed, Reach};
use super::record::{Record, Tokens};
use super::words;
use crate::agent::reply::Refusal;
use crate::security::Secret;
use base64::Engine;
use serde_json::{json, Map, Value};
use std::ops::RangeInclusive;
use url::Url;

const NAME: &str = "OpenAlgo";
const MAX_CLIENT_ID: usize = 1024;
const MAX_TOKEN: usize = 16_384;
const MAX_SCOPE: usize = 4096;
/// Printable ASCII without the space.
const PLAIN: RangeInclusive<char> = '\x21'..='\x7e';

/// How a program proves itself at a token address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// By PKCE alone: it has no secret.
    None,
    /// Its secret in an HTTP Basic header.
    Basic,
    /// Its secret in the form.
    Form,
}

impl Proof {
    pub const ALL: [Proof; 3] = [Proof::None, Proof::Basic, Proof::Form];

    pub fn as_str(self) -> &'static str {
        match self {
            Proof::None => "none",
            Proof::Basic => "client_secret_basic",
            Proof::Form => "client_secret_post",
        }
    }

    pub fn named(name: &str) -> Option<Proof> {
        Self::ALL.into_iter().find(|p| p.as_str() == name)
    }
}

/// A program registered at a service.
#[derive(Clone)]
pub struct Client {
    pub id: String,
    pub secret: Option<Secret>,
    pub proof: Proof,
    /// The trader made it, so the next sign-in uses it again.
    pub own: bool,
}

/// A client the trader made at the service, as they entered it.
#[derive(Clone)]
pub struct OwnClient {
    pub id: String,
    pub secret: Option<Secret>,
}

fn plain(text: &str, limit: usize) -> bool {
    !text.is_empty() && text.len() <= limit && text.chars().all(|c| PLAIN.contains(&c))
}

impl OwnClient {
    /// `{id, secret?}` of a request; nothing when it has none.
    pub fn given(body: &Map<String, Value>) -> Result<Option<OwnClient>, Refusal> {
        let given = match body.get("client") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Object(given)) => given,
            Some(_) => return Err(Refusal::bad_request(words::BAD_CLIENT_ID)),
        };
        let id = given.get("id").and_then(Value::as_str).unwrap_or_default();
        if !plain(id.trim(), MAX_CLIENT_ID) {
            return Err(Refusal::bad_request(words::BAD_CLIENT_ID));
        }
        let secret = match given.get("secret") {
            None | Some(Value::Null) => None,
            Some(Value::String(secret)) if secret.is_empty() => None,
            Some(Value::String(secret)) if plain(secret, MAX_TOKEN) => Some(Secret::new(secret)),
            Some(_) => return Err(Refusal::bad_request(words::BAD_CLIENT_SECRET)),
        };
        Ok(Some(OwnClient {
            id: id.trim().to_string(),
            secret,
        }))
    }

    /// It, as this service takes it.
    pub fn at(self, service: &Service) -> Client {
        Client {
            proof: proof_for(service, self.secret.is_some()),
            id: self.id,
            secret: self.secret,
            own: true,
        }
    }
}

/// RFC 8414 section 2: a service that does not say takes HTTP Basic.
fn proof_for(service: &Service, has_secret: bool) -> Proof {
    let takes = |proof: Proof| match &service.proofs {
        None => proof == Proof::Basic,
        Some(listed) => listed.iter().any(|p| p == proof.as_str()),
    };
    match has_secret {
        false => Proof::None,
        true if !takes(Proof::Basic) && takes(Proof::Form) => Proof::Form,
        true => Proof::Basic,
    }
}

/// Register OpenAlgo for one sign-in that comes back to `redirect`. Afresh
/// each time: services drop the ones not used for a while.
pub async fn register(
    reach: &Reach,
    service: &Service,
    redirect: &str,
    title: &str,
) -> Result<Client, Refusal> {
    let Some(address) = &service.registration else {
        return Err(words::conflict(words::NO_REGISTRATION));
    };
    // RFC 7591 section 2: a list without `none` takes no program without a
    // secret.
    let asked = match &service.proofs {
        Some(listed) if !listed.iter().any(|p| p == Proof::None.as_str()) => {
            let form = listed.iter().any(|p| p == Proof::Form.as_str());
            if form {
                Proof::Form
            } else {
                Proof::Basic
            }
        }
        _ => Proof::None,
    };
    let wanted = json!({
        "client_name": NAME,
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": asked.as_str(),
    });
    let answer = reach
        .json(address, &wanted, "application/json")
        .await
        .map_err(|_| Refusal::new(502, words::UNREACHABLE, None))?;
    let id = answer
        .text("client_id")
        .filter(|id| plain(id, MAX_CLIENT_ID));
    let Some(id) = id.filter(|_| answer.ok()) else {
        return Err(refusal(title, "to register OpenAlgo", &answer));
    };
    let secret = answer.text("client_secret").filter(|s| plain(s, MAX_TOKEN));
    let issued = answer
        .text("token_endpoint_auth_method")
        .and_then(Proof::named);
    Ok(Client {
        id: id.to_string(),
        proof: match (secret, issued) {
            (None, _) => Proof::None,
            (Some(_), Some(proof)) if proof != Proof::None => proof,
            (Some(_), _) if asked != Proof::None => asked,
            (Some(_), _) => proof_for(service, true),
        },
        secret: secret.map(Secret::new),
        own: false,
    })
}

/// A service's refusal, with its short error code when that is one.
pub fn refusal(title: &str, step: &str, answer: &Answer) -> Refusal {
    words::refused_by(title, step, answer.status, error_code(answer))
}

/// The OAuth error code of an answer, when it is a plain code that can be
/// repeated.
pub fn error_code(answer: &Answer) -> Option<&str> {
    answer.text("error").filter(|code| {
        (1..=64).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase() || c == '_')
    })
}

/// Ask a token or revocation address, as `client`. Its id is in the form
/// whatever the proof is: some services read it only there.
pub async fn ask(
    reach: &Reach,
    address: &Url,
    client: &Client,
    fields: &[(&str, &str)],
) -> Result<Answer, Failed> {
    let mut form = fields.to_vec();
    form.push(("client_id", client.id.as_str()));
    let secret = client.secret.as_ref();
    let basic = match (client.proof, secret) {
        (Proof::Basic, Some(secret)) => Some(basic(&client.id, secret)),
        (Proof::Form, Some(secret)) => {
            form.push(("client_secret", secret.expose()));
            None
        }
        _ => None,
    };
    reach.form(address, &form, basic.as_ref()).await
}

/// RFC 6749 section 2.3.1: both parts are form-encoded before they are
/// joined.
fn basic(id: &str, secret: &Secret) -> Secret {
    let coded =
        |text: &str| url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    let pair = zeroize::Zeroizing::new(format!("{}:{}", coded(id), coded(secret.expose())));
    let encoded = base64::engine::general_purpose::STANDARD.encode(pair.as_bytes());
    Secret::new(format!("Basic {}", encoded))
}

/// The tokens of an answer, or nothing when it has no access OpenAlgo can
/// use. What a renewal leaves out has not changed (RFC 6749 sections 5.1
/// and 6).
pub fn tokens(
    answer: &Answer,
    before: Option<&Tokens>,
    asked: Option<&str>,
    now: f64,
) -> Option<Tokens> {
    let token = |name: &str| {
        let text = answer.text(name).filter(|t| plain(t, MAX_TOKEN))?;
        Some(Secret::new(text))
    };
    let lasts = answer.body.get("expires_in").and_then(Value::as_f64);
    let scope = answer.text("scope").filter(|s| s.len() <= MAX_SCOPE);
    Some(Tokens {
        access: token("access_token")?,
        refresh: token("refresh_token").or_else(|| before.and_then(|b| b.refresh.clone())),
        expires_at: lasts.filter(|s| *s > 0.0).map(|s| now + s),
        scope: scope
            .or(asked)
            .or_else(|| before.and_then(|b| b.scope.as_deref()))
            .map(str::to_string),
    })
}

/// Access of OpenAlgo's own for a client ID and secret (RFC 6749 section
/// 4.4).
pub async fn own_access(
    reach: &Reach,
    (issuer, token_address): (&str, &Url),
    client: &Client,
    scope: Option<&str>,
) -> Result<Answer, Failed> {
    let mut fields = vec![("grant_type", CLIENT_CREDENTIALS)];
    fields.extend(resource_for(issuer, reach.connector().as_str()));
    fields.extend(scope.map(|scope| ("scope", scope)));
    ask(reach, token_address, client, &fields).await
}

/// End a sign-in's tokens at the service, where it offers that. What is
/// forgotten here is forgotten whatever comes of it.
pub async fn revoke(reach: &Reach, record: &Record) {
    let Some((address, tokens)) = record.revocation.as_ref().zip(record.tokens.as_ref()) else {
        return;
    };
    let token = tokens.refresh.as_ref().unwrap_or(&tokens.access);
    let asked = ask(reach, address, &record.client, &[("token", token.expose())]).await;
    if !asked.is_ok_and(|answer| answer.ok()) {
        tracing::info!("A connector's sign-in was forgotten here; its service did not confirm it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(proofs: Option<&[&str]>) -> Service {
        Service {
            issuer: "https://auth.example.com".into(),
            page: None,
            token: Url::parse("https://auth.example.com/token").unwrap(),
            registration: None,
            revocation: None,
            scopes: Vec::new(),
            proofs: proofs.map(|p| p.iter().map(|m| m.to_string()).collect()),
            own_access: false,
            names_itself: false,
        }
    }

    /// The web's `test_token_auth_method_follows_the_metadata`.
    #[test]
    fn a_secret_is_proven_the_way_the_service_takes_it() {
        for (listed, expected) in [
            (None, Proof::Basic),
            (
                Some(&["client_secret_basic", "client_secret_post"][..]),
                Proof::Basic,
            ),
            (Some(&["client_secret_post"][..]), Proof::Form),
            (Some(&["private_key_jwt"][..]), Proof::Basic),
        ] {
            assert_eq!(proof_for(&service(listed), true), expected, "{:?}", listed);
            assert_eq!(proof_for(&service(listed), false), Proof::None);
        }
    }

    #[test]
    fn both_parts_of_a_basic_header_are_encoded() {
        let value = basic("my app", &Secret::new("s:e/c"));
        let coded = value.expose().strip_prefix("Basic ").unwrap();
        let text = base64::engine::general_purpose::STANDARD
            .decode(coded)
            .unwrap();
        assert_eq!(text, b"my+app:s%3Ae%2Fc");
    }

    #[test]
    fn only_a_plain_error_code_is_repeated() {
        for (given, kept) in [
            (json!("invalid_grant"), Some("invalid_grant")),
            (json!("Read <b>this</b>"), None),
            (json!("a".repeat(65)), None),
            (json!(""), None),
            (json!(5), None),
        ] {
            let body = json!({"error": given}).as_object().cloned().unwrap();
            let answer = Answer {
                status: 400,
                body,
                challenge: None,
            };
            assert_eq!(error_code(&answer), kept);
        }
    }

    #[test]
    fn a_renewal_keeps_what_the_answer_leaves_out() {
        let before = Tokens {
            access: Secret::new("old-access"),
            refresh: Some(Secret::new("old-refresh")),
            expires_at: Some(5.0),
            scope: Some("read".into()),
        };
        let answer = |body: Value| Answer {
            status: 200,
            body: body.as_object().cloned().unwrap(),
            challenge: None,
        };
        let short = answer(json!({"access_token": "new-access", "expires_in": 60}));
        let now = tokens(&short, Some(&before), None, 100.0).unwrap();
        assert_eq!(now.access.expose(), "new-access");
        assert_eq!(now.refresh.unwrap().expose(), "old-refresh");
        assert_eq!(
            (now.expires_at, now.scope.as_deref()),
            (Some(160.0), Some("read"))
        );
        for useless in [
            json!({}),
            json!({"access_token": ""}),
            json!({"access_token": "with a space"}),
            json!({"access_token": "line\nbreak"}),
            json!({"access_token": "a".repeat(MAX_TOKEN + 1)}),
        ] {
            assert!(tokens(&answer(useless), Some(&before), None, 0.0).is_none());
        }
    }
}
