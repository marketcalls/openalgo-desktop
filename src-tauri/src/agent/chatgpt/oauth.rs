// Partly ported from OpenMausBot (server/drivers/chatgpt-plan-auth.ts), Copyright 2026
// Milind Soni and OpenMausBot contributors, Apache License 2.0, by way of OpenAlgo web's
// services/agent/chatgpt_oauth.py; changed: ported to Rust and adapted.
//! OpenAI's sign-in service: the page the trader approves on, and the
//! requests for keys, tokens and revocation.
//!
//! The protocol is OpenAI's "ChatGPT plan usage" for open-source tools
//! (developers.openai.com/siwc/token-sharing-open-source/sign-in): an
//! authorization code with PKCE S256, a callback on `http://127.0.0.1` whose
//! port may vary, and a client id issued to this install on its first
//! sign-in.
//!
//! Every request has a 15 s limit, follows no redirect and reads at most
//! 1 MiB. A failure is logged by its kind only: an error's text can quote
//! the body, which holds a code or a refresh token.

use super::words::{self, Refused};
use crate::security::Secret;
use base64::Engine;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// The client id of a first sign-in; OpenAI's answer names the issued one.
pub const FIRST_CLIENT_ID: &str = "dynamic_agent_client";
/// The name OpenAI's page shows on a first sign-in.
const AGENT_NAME: &str = "openalgo";
/// The permission to spend the plan's usage. Without it a sign-in proves
/// the account and nothing more.
pub const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY: usize = 1024 * 1024;
/// The longest token or code read.
pub const MAX_TEXT: usize = 65_536;
const REVOKE_RETRY: Duration = Duration::from_millis(250);

/// Where the sign-in and the plan's requests go. Only a test can name
/// another place, and only one on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub issuer: String,
    /// The API the plan's tokens are for (its `resource`), without a slash.
    pub resource: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            issuer: "https://auth.openai.com".into(),
            resource: "https://api.openai.com/v1".into(),
        }
    }
}

impl Endpoints {
    #[cfg(test)]
    pub fn local(port: u16) -> Endpoints {
        Endpoints {
            issuer: format!("http://127.0.0.1:{}", port),
            resource: format!("http://127.0.0.1:{}/v1", port),
        }
    }

    fn token_url(&self) -> String {
        format!("{}/api/accounts/oauth/token", self.issuer)
    }
}

/// `n` random bytes as base64url text: a state, a nonce or a PKCE verifier.
pub fn random_text(n: usize) -> Secret {
    let mut bytes = zeroize::Zeroizing::new(vec![0u8; n]);
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    Secret::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&bytes[..]))
}

/// What one sign-in's page address is built from.
pub struct PageRequest<'a> {
    /// The issued client id, once there is one.
    pub client_id: Option<&'a str>,
    pub host_id: &'a str,
    /// The account signed in before, so OpenAI's page offers it.
    pub login_hint: Option<&'a str>,
    /// The saved sign-in lacks [`PLAN_SCOPE`]: ask for it again.
    pub ask_consent: bool,
    pub redirect_uri: &'a str,
    pub state: &'a Secret,
    pub nonce: &'a Secret,
    pub verifier: &'a Secret,
}

/// OpenAI's page for one sign-in. It carries the state and the nonce, so it
/// is a secret to everyone but the browser that opens it.
pub fn page_url(e: &Endpoints, r: &PageRequest<'_>) -> Secret {
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(r.verifier.expose().as_bytes()));
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("client_id", r.client_id.unwrap_or(FIRST_CLIENT_ID));
    q.append_pair("ext_agent_host_id", r.host_id);
    // The name only on a first registration, the hint only for an account
    // that signed in before (OpenAI's sign-in page).
    match (r.client_id, r.login_hint) {
        (None, _) => {
            q.append_pair("agent_name_hint", AGENT_NAME);
        }
        (Some(_), Some(hint)) => {
            q.append_pair("login_hint", hint);
        }
        (Some(_), None) => {}
    }
    if r.ask_consent {
        q.append_pair("prompt", "consent");
    }
    q.append_pair("response_type", "code");
    q.append_pair("redirect_uri", r.redirect_uri);
    q.append_pair("scope", SCOPES);
    q.append_pair("resource", e.resource.as_str());
    q.append_pair("state", r.state.expose());
    q.append_pair("nonce", r.nonce.expose());
    q.append_pair("code_challenge_method", "S256");
    q.append_pair("code_challenge", &challenge);
    Secret::new(format!(
        "{}/api/accounts/authorize?{}",
        e.issuer,
        q.finish()
    ))
}

/// One answer: its status, and its JSON object (empty when it was not one).
pub struct Reply {
    pub status: u16,
    pub body: Map<String, Value>,
}

impl Reply {
    /// OpenAI's error code: `error` as text, or `error.code`.
    pub fn error_code(&self) -> Option<&str> {
        let error = self.body.get("error")?;
        error
            .as_str()
            .or_else(|| error.get("code").and_then(Value::as_str))
    }
}

/// Send one request and read its answer, within the limits above.
pub async fn send(request: reqwest_agent::RequestBuilder) -> Result<Reply, Refused> {
    let failed = |kind: &str| {
        tracing::error!("A ChatGPT sign-in request failed: {}", kind);
        words::UNREACHABLE
    };
    let mut response = request
        .timeout(TIMEOUT)
        .header("User-Agent", "OpenAlgo")
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| failed(crate::agent::outbound::error_kind(&e)))?;
    let status = response.status().as_u16();
    let mut bytes = zeroize::Zeroizing::new(Vec::<u8>::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| failed(crate::agent::outbound::error_kind(&e)))?
    {
        if bytes.len() + chunk.len() > MAX_BODY {
            return Err(failed("the answer is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    Ok(Reply { status, body })
}

pub fn client() -> Result<reqwest_agent::Client, Refused> {
    crate::agent::outbound::client().map_err(|e| {
        tracing::error!("The ChatGPT sign-in could not build its HTTP client: {}", e);
        words::UNREACHABLE
    })
}

/// The fields as a form's body. In a function of its own: the encoder cannot
/// be held while a request waits.
fn form_body(fields: &[(&str, &str)]) -> Secret {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    for (name, value) in fields {
        form.append_pair(name, value);
    }
    Secret::new(form.finish())
}

async fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Reply, Refused> {
    let request = client()?
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body(fields).expose().to_string());
    send(request).await
}

/// OpenAI's published signing keys.
pub async fn signing_keys(e: &Endpoints) -> Result<super::identity::Keys, Refused> {
    let url = format!("{}/.well-known/jwks.json", e.issuer);
    let reply = send(client()?.get(url)).await?;
    if reply.status != 200 {
        tracing::error!("ChatGPT's account keys answered HTTP {}", reply.status);
        return Err(words::KEYS_UNAVAILABLE);
    }
    super::identity::Keys::parse(&reply.body).ok_or(words::KEYS_UNAVAILABLE)
}

/// Trade an approved sign-in's code for its tokens.
pub async fn exchange_code(
    e: &Endpoints,
    client_id: &str,
    code: &Secret,
    verifier: &Secret,
    redirect_uri: &str,
) -> Result<Reply, Refused> {
    let fields = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code.expose()),
        ("code_verifier", verifier.expose()),
        ("redirect_uri", redirect_uri),
        ("resource", e.resource.as_str()),
    ];
    post_form(&e.token_url(), &fields).await
}

/// Trade a refresh token for new tokens. OpenAI accepts each refresh token
/// once, so the caller keeps what this returns or the sign-in is lost.
pub async fn renew(e: &Endpoints, client_id: &str, refresh: &Secret) -> Result<Reply, Refused> {
    let fields = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh.expose()),
        ("resource", e.resource.as_str()),
    ];
    post_form(&e.token_url(), &fields).await
}

/// End a refresh token at OpenAI, trying twice; true when it was confirmed.
/// The address comes from OpenAI's own configuration and is used only on
/// OpenAI's own origin, so a changed answer cannot send the token elsewhere.
pub async fn revoke(e: &Endpoints, client_id: &str, refresh: &Secret) -> bool {
    let Some(endpoint) = revocation_endpoint(e).await else {
        return false;
    };
    let fields = [
        ("token", refresh.expose()),
        ("token_type_hint", "refresh_token"),
        ("client_id", client_id),
    ];
    for attempt in 0..2 {
        match post_form(&endpoint, &fields).await {
            Ok(r) if r.status == 200 => return true,
            Ok(r) if r.status < 500 => return false,
            _ if attempt == 0 => tokio::time::sleep(REVOKE_RETRY).await,
            _ => {}
        }
    }
    false
}

async fn revocation_endpoint(e: &Endpoints) -> Option<String> {
    let url = format!("{}/.well-known/openid-configuration", e.issuer);
    let reply = send(client().ok()?.get(url)).await.ok()?;
    let text = |key: &str| reply.body.get(key).and_then(Value::as_str);
    let endpoint = text("revocation_endpoint")?;
    let own = url::Url::parse(&e.issuer).ok()?.origin();
    let usable = reply.status == 200
        && text("issuer") == Some(e.issuer.as_str())
        && url::Url::parse(endpoint).is_ok_and(|u| u.origin() == own);
    usable.then(|| endpoint.to_string())
}
