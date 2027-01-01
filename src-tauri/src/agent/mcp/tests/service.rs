//! A service that signs people in to the connector "Acme", for the sign-in
//! tests: its documents, registration, tokens and revocation answered by a
//! local server, and the connector's own server, which takes only the access
//! given last.

use super::desk::{acme, desk, object, Desk};
use crate::agent::mcp::adding;
use crate::agent::mcp::oauth::flow::{self, Arrived, Back, Page};
use crate::agent::mcp::testing::{reply_raw, respond};
use crate::agent::outbound::fake::{Answer, FakeServer, Seen};
use crate::agent::reply::Refusal;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) const OWNER: &str = "session-of-the-trader";
pub(super) const ABOUT: &str = "/.well-known/oauth-protected-resource/mcp";
pub(super) const METADATA: &str = "/.well-known/oauth-authorization-server";

/// Fake tokens, put together here so that no scanner reads one as a key.
pub(super) fn token(kind: &str, n: u32) -> String {
    ["acme", kind, "fake", &format!("{:04}", n)].join("-")
}

pub(super) fn gives(n: u32, lasts: i64) -> Answer {
    Answer::json(
        200,
        json!({"access_token": token("access", n), "refresh_token": token("refresh", n),
               "token_type": "Bearer", "expires_in": lasts}),
    )
}

pub(super) struct Signing {
    pub(super) d: Desk,
    pub(super) http: FakeServer,
    /// The access the connector's server takes.
    pub(super) takes: Arc<Mutex<String>>,
}

pub(super) async fn signing() -> Signing {
    let s = Signing {
        d: desk(),
        http: FakeServer::start().await,
        takes: Arc::new(Mutex::new(token("access", 1))),
    };
    let about = Answer::json(200, json!({"authorization_servers": [s.http.url("")]}));
    s.http.script(ABOUT, vec![about]);
    s.http
        .script(METADATA, vec![Answer::json(200, s.metadata())]);
    s.http
        .script("/mcp", vec![Answer::json(401, json!({"error": "who"}))]);
    let client = json!({"client_id": "registered-1", "redirect_uris": []});
    s.http.script("/register", vec![Answer::json(201, client)]);
    s.http.script("/token", vec![gives(1, 3600)]);
    s.http.script("/revoke", vec![Answer::json(200, json!({}))]);
    for method in ["initialize", "tools/list", "tools/call"] {
        let takes = s.takes.clone();
        s.d.server.on(
            method,
            respond(move |server, seen| {
                let wanted = format!("Bearer {}", takes.lock());
                match seen.headers.get("Authorization") {
                    Some(sent) if *sent == wanted => server.default_reply(seen),
                    _ => Ok(reply_raw(401, &[], "who are you?")),
                }
            }),
        );
    }
    s
}

impl Signing {
    pub(super) fn url(&self) -> String {
        self.http.url("/mcp")
    }

    pub(super) fn metadata(&self) -> Value {
        json!({
            "issuer": self.http.url(""),
            "authorization_endpoint": self.http.url("/authorize"),
            "token_endpoint": self.http.url("/token"),
            "registration_endpoint": self.http.url("/register"),
            "revocation_endpoint": self.http.url("/revoke"),
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none", "client_secret_basic"],
        })
    }

    /// The service says something else of itself.
    pub(super) fn says(&self, change: Value) {
        let mut all = object(self.metadata());
        for (name, value) in object(change) {
            all.insert(name, value);
        }
        let all: Map<String, Value> = all.into_iter().filter(|(_, v)| !v.is_null()).collect();
        self.http
            .script(METADATA, vec![Answer::json(200, Value::Object(all))]);
    }

    pub(super) fn form(&self, change: Value) -> Map<String, Value> {
        let mut form = object(acme());
        form.insert("url".into(), self.url().into());
        form.insert("auth_method".into(), "oauth".into());
        form.insert("headers".into(), json!({}));
        form.extend(object(change));
        form
    }

    pub(super) fn back(&self) -> Back {
        Back::ThisComputer(self.d.t.ctx.server_config().http_port)
    }

    pub(super) async fn begin(&self) -> Result<Value, Refusal> {
        self.begin_with(json!({})).await
    }

    pub(super) async fn begin_with(&self, change: Value) -> Result<Value, Refusal> {
        let at = (OWNER.to_string(), self.back());
        adding::sign_in_new(&self.d.t.ctx, &self.form(change), at).await
    }

    /// The browser comes back to this computer with `query`.
    pub(super) fn came(&self, query: &str) -> Page {
        let host = format!("127.0.0.1:{}", self.d.t.ctx.server_config().http_port);
        self.arrived(&Arrived {
            query,
            local: true,
            host: Some(&host),
            session: None,
        })
    }

    pub(super) fn arrived(&self, arrived: &Arrived<'_>) -> Page {
        let app = &self.d.t.ctx;
        app.agent.mcp().sign_ins().arrived(app, arrived)
    }

    pub(super) fn status(&self, id: &str) -> Value {
        let app = &self.d.t.ctx;
        app.agent.mcp().sign_ins().status(app, OWNER, id).unwrap()
    }

    pub(super) async fn finish(&self, id: &str) -> Result<String, Refusal> {
        flow::finish(&self.d.t.ctx, OWNER, id).await
    }

    /// A whole sign-in begun as `begun` says.
    pub(super) async fn through(&self, begun: &Value) -> Result<String, Refusal> {
        let state = &asked_of(begun)["state"];
        assert_eq!(self.came(&format!("code=c0de&state={}", state)).status, 200);
        self.finish(id_of(begun)).await
    }

    /// "Acme" added and signed in to.
    pub(super) async fn signed_in(&self) {
        let begun = self.begin().await.unwrap();
        assert_eq!(self.through(&begun).await.unwrap(), "acme");
    }

    /// The forms sent to an address of the service, oldest first.
    pub(super) fn forms(&self, path: &str) -> Vec<HashMap<String, String>> {
        self.http.seen_at(path).iter().map(form_of).collect()
    }

    /// The sign-in as the page shows it.
    pub(super) fn state(&self) -> Value {
        self.d.shown("acme")["sign_in"]["state"].clone()
    }
}

pub(super) fn form_of(seen: &Seen) -> HashMap<String, String> {
    url::form_urlencoded::parse(&seen.body)
        .into_owned()
        .collect()
}

pub(super) fn id_of(begun: &Value) -> &str {
    begun["flow_id"].as_str().unwrap()
}

/// What the page that was opened asks the service for.
pub(super) fn asked_of(begun: &Value) -> HashMap<String, String> {
    let page = url::Url::parse(begun["authorization_url"].as_str().unwrap()).unwrap();
    page.query_pairs().into_owned().collect()
}
