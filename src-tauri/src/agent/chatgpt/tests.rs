//! Tests of the ChatGPT plan against a local stand-in for OpenAI: its
//! sign-in service and its API (no real sign-in, no real key, no paid
//! call). The cases are the web's `test_agent_chatgpt_oauth.py`,
//! `..._wiring.py` and `..._models.py`, plus the desktop's own.

mod callback;
mod custody;
mod identity;
mod import;
mod models;
mod record;
mod request;
mod signin;

use super::oauth::Endpoints;
use super::record::{Record, Stored, Tokens};
use super::signin::{LoginState, LoginStatus, SignIn};
use super::ChatGptPlan;
use crate::agent::outbound::fake::{Answer, FakeServer};
use crate::security::{Secret, Unlocked};
use crate::state::testing::TestCtx;
use base64::Engine;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const CLIENT: &str = "app_openalgo_test";
const SUBJECT: &str = "user-1";
const EMAIL: &str = "trader@example.com";
const ALL_SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const NO_PLAN: &str = "openid profile email offline_access";

const KEYS: &str = "/.well-known/jwks.json";
const CONFIGURATION: &str = "/.well-known/openid-configuration";
const TOKEN: &str = "/api/accounts/oauth/token";
const REVOKE: &str = "/api/accounts/oauth/revoke";

fn ctx() -> TestCtx {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    t
}

fn b64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// An ES256 signing key made for one test.
struct Signer {
    id: &'static str,
    pair: EcdsaKeyPair,
    random: ring::rand::SystemRandom,
}

impl Signer {
    fn new(id: &'static str) -> Signer {
        let random = ring::rand::SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let made = EcdsaKeyPair::generate_pkcs8(alg, &random).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(alg, made.as_ref(), &random).unwrap();
        Signer { id, pair, random }
    }

    fn published(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({"kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": self.id,
               "x": b64(&point[1..33]), "y": b64(&point[33..])})
    }

    fn sign_with(&self, header: Value, claims: &Value) -> String {
        let message = format!("{}.{}", b64(header.to_string()), b64(claims.to_string()));
        let signature = self.pair.sign(&self.random, message.as_bytes()).unwrap();
        format!("{}.{}", message, b64(signature))
    }

    fn sign(&self, claims: &Value) -> String {
        self.sign_with(json!({"alg": "ES256", "kid": self.id}), claims)
    }
}

/// OpenAI as a test needs it, and the plan installed on it.
struct Issuer {
    fake: FakeServer,
    signer: Signer,
    plan: Arc<SignIn>,
}

impl Issuer {
    async fn start(t: &TestCtx) -> Issuer {
        Issuer::with_lifetime(t, Duration::from_secs(900)).await
    }

    async fn with_lifetime(t: &TestCtx, lifetime: Duration) -> Issuer {
        let fake = FakeServer::start().await;
        let signer = Signer::new("key-1");
        fake.script(
            KEYS,
            vec![Answer::json(200, json!({"keys": [signer.published()]}))],
        );
        let configuration =
            json!({"issuer": fake.url(""), "revocation_endpoint": fake.url(REVOKE)});
        fake.script(CONFIGURATION, vec![Answer::json(200, configuration)]);
        fake.script(REVOKE, vec![Answer::json(200, json!({}))]);
        let plan = ChatGptPlan::at(Endpoints::local(fake.port), lifetime);
        t.ctx.agent.set_plan(Arc::new(plan));
        let plan = super::sign_in_of(&t.ctx).unwrap();
        Issuer { fake, signer, plan }
    }

    /// The claims of a good ID token.
    fn claims(&self, t: &TestCtx) -> Value {
        let now = now(t);
        json!({"iss": self.fake.url(""), "aud": CLIENT, "sub": SUBJECT, "email": EMAIL,
               "iat": now, "exp": now + 3600})
    }

    /// The token endpoint's good answer, its tokens named after `salt`.
    fn tokens(&self, t: &TestCtx, salt: &str) -> Value {
        json!({
            "token_type": "Bearer",
            "access_token": format!("access-{}", salt),
            "refresh_token": format!("refresh-{}", salt),
            "id_token": self.signer.sign(&self.claims(t)),
            "expires_in": 3600,
            "scope": ALL_SCOPES,
        })
    }

    fn answer_token(&self, status: u16, body: Value) {
        self.fake.script(TOKEN, vec![Answer::json(status, body)]);
    }

    /// The fields of each request to the token endpoint.
    fn token_posts(&self) -> Vec<HashMap<String, String>> {
        self.fake
            .seen_at(TOKEN)
            .iter()
            .map(|s| pairs(&s.text()))
            .collect()
    }

    /// A saved sign-in whose access token has `left` seconds.
    fn signed_in(&self, t: &TestCtx, left: i64) -> Record {
        let record = Record {
            client_id: CLIENT.into(),
            subject: SUBJECT.into(),
            email: Some(EMAIL.into()),
            host_id: "urn:uuid:7d5a7b3a-3a53-4c57-9d0b-3f0a54a4a001".into(),
            transferred: false,
            tokens: Some(Tokens {
                access: Secret::new("access-saved"),
                refresh: Secret::new("refresh-saved"),
                id: Secret::new(self.signer.sign(&self.claims(t))),
                scopes: ALL_SCOPES.split(' ').map(str::to_string).collect(),
                expires_at: (now(t) + left) as f64,
                earliest_refresh_at: None,
            }),
        };
        put(t, &record);
        record
    }
}

fn now(t: &TestCtx) -> i64 {
    t.ctx.now().timestamp()
}

fn pairs(text: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(text.as_bytes())
        .into_owned()
        .collect()
}

fn put(t: &TestCtx, record: &Record) {
    assert!(super::record::save(&t.ctx, record));
}

fn stored(t: &TestCtx) -> Stored {
    super::record::load(&t.ctx.sqlite.conn().unwrap(), &t.ctx.security).unwrap()
}

fn saved(t: &TestCtx) -> Option<Record> {
    stored(t).record()
}

/// A record's text, for "nothing changed".
fn text(record: &Record) -> String {
    let tokens = record.tokens.as_ref().map(|t| {
        format!(
            "{} {} {} {:?} {} {:?}",
            t.access.expose(),
            t.refresh.expose(),
            t.id.expose(),
            t.scopes,
            t.expires_at,
            t.earliest_refresh_at
        )
    });
    format!(
        "{} {} {:?} {} {} {:?}",
        record.client_id, record.subject, record.email, record.host_id, record.transferred, tokens
    )
}

/// Make every write of the saved sign-in fail.
fn refuse_saves(t: &TestCtx) {
    let refuse = "BEGIN SELECT RAISE(ABORT, 'refused by the test'); END;";
    let sql = format!(
        "CREATE TRIGGER no_insert BEFORE INSERT ON ag_secret {refuse}
         CREATE TRIGGER no_update BEFORE UPDATE ON ag_secret {refuse}"
    );
    t.ctx.sqlite.conn().unwrap().execute_batch(&sql).unwrap();
}

/// Wait (bounded) for a condition the code under test makes true.
async fn until(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {}",
            what
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// OpenAI's page as a browser was sent to it.
struct Page {
    query: HashMap<String, String>,
}

impl Page {
    fn of(url: &str) -> Page {
        let (_, query) = url.split_once('?').unwrap();
        Page {
            query: pairs(query),
        }
    }

    fn get(&self, name: &str) -> &str {
        self.query.get(name).map(String::as_str).unwrap_or_default()
    }

    /// The browser comes back with these parameters; the page it gets.
    async fn come_back(&self, fields: &[(&str, &str)]) -> (u16, String) {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let address = format!("{}?{}", self.get("redirect_uri"), query);
        let client = crate::agent::outbound::client().unwrap();
        let answer = client.get(address).send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    /// The callback of an approved sign-in.
    async fn approve(&self) {
        let fields = [
            ("code", "code-1"),
            ("state", self.get("state")),
            ("client_id", CLIENT),
            ("scope", ALL_SCOPES),
        ];
        assert_eq!(self.come_back(&fields).await.0, 200);
    }
}

async fn ended(plan: &SignIn) -> LoginStatus {
    until("the sign-in to end", || {
        plan.snapshot().state != LoginState::Pending
    })
    .await;
    plan.snapshot()
}
