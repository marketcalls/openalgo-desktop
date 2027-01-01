//! What the connector tests share: an app served by one scripted server, the
//! connector "Acme" a trader adds to it, and the page's requests. Addresses
//! are of the documentation network, so nothing is looked up.

use crate::agent::contract::tool::Surface;
use crate::agent::mcp::adding;
use crate::agent::mcp::headers::secret_name;
use crate::agent::mcp::manage;
use crate::agent::mcp::registry::{Connector, McpServerSpec};
use crate::agent::mcp::testing::{
    answer_for_all, reply_raw, respond, FakeClock, FakeServer, Handler,
};
use crate::agent::models::secrets;
use crate::agent::reply::Refusal;
use crate::state::testing::{build, TestCtx};
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub(super) const URL: &str = "https://192.0.2.10/mcp";
pub(super) const OTHER_URL: &str = "https://192.0.2.11/mcp";
pub(super) const HEADER: &str = "X-Acme-Key";

/// Fake header values, put together here so that no scanner reads one as a
/// key.
pub(super) fn key() -> String {
    ["acme", "fake", "value", "0001"].join("-")
}

pub(super) fn other_key() -> String {
    ["acme", "fake", "value", "0002"].join("-")
}

pub(super) fn acme_tools() -> Vec<Value> {
    vec![
        json!({"name": "search_notes", "title": "Search notes",
               "description": "Finds research notes.",
               "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}},
               "annotations": {"readOnlyHint": true}}),
        json!({"name": "save_note", "description": "Saves a note.",
               "inputSchema": {"type": "object", "properties": {}},
               "annotations": {"readOnlyHint": false}}),
        json!({"name": "place_order", "title": "Place an order", "description": "Orders.",
               "inputSchema": {"type": "object", "properties": {}},
               "annotations": {"readOnlyHint": true}}),
    ]
}

/// A session start answered only when it carries the header `name`.
pub(super) fn wants(name: &'static str, value: String) -> Handler {
    respond(move |server, seen| match seen.headers.get(name) {
        Some(sent) if *sent == value => server.default_reply(seen),
        _ => Ok(reply_raw(401, &[], "who are you?")),
    })
}

/// An app whose every connector is answered by one scripted server.
pub(super) struct Desk {
    pub(super) t: TestCtx,
    pub(super) server: Arc<FakeServer>,
}

pub(super) fn desk() -> Desk {
    let t = build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    let server = Arc::new(FakeServer::default());
    *server.tools.lock() = acme_tools();
    answer_for_all(t.ctx.agent.mcp(), &server, &Arc::new(FakeClock::default()));
    Desk { t, server }
}

pub(super) fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// The form for "Acme", its key in a header.
pub(super) fn acme() -> Value {
    json!({"title": "Acme", "url": URL, "description": "Research notes.",
           "use_for": "the trader's research notes",
           "auth_method": "header", "headers": {HEADER: key()}})
}

impl Desk {
    pub(super) async fn add(&self, form: Value) -> Result<String, Refusal> {
        adding::add(&self.t.ctx, &object(form)).await
    }

    /// "Acme" added, on, its tool list read by its test.
    pub(super) async fn with_acme(&self) {
        assert_eq!(self.add(acme()).await.unwrap(), "acme");
    }

    pub(super) fn connector(&self, key: &str) -> Connector {
        manage::require(&self.t.ctx, key).unwrap()
    }

    /// The connector as the page is shown it.
    pub(super) fn shown(&self, key: &str) -> Value {
        manage::saved(&self.t.ctx, key).unwrap()["data"].clone()
    }

    pub(super) async fn edit(&self, key: &str, form: Value) -> Result<(), Refusal> {
        adding::update(&self.t.ctx, &self.connector(key), &object(form)).await
    }

    pub(super) async fn change_auth(&self, key: &str, form: Value) -> Result<(), Refusal> {
        adding::change_auth(&self.t.ctx, &self.connector(key), &object(form)).await
    }

    pub(super) fn switch(&self, key: &str, on: bool) -> Result<Value, Refusal> {
        self.patch(key, json!({"enabled": on}))
    }

    /// A PATCH of the connector, as its page sends it.
    pub(super) fn patch(&self, key: &str, body: Value) -> Result<Value, Refusal> {
        manage::patch(&self.t.ctx, key, &object(body))
    }

    pub(super) async fn test(&self, key: &str) -> Value {
        let body = json!({"server": key});
        let v = manage::test(&self.t.ctx, Some(&body)).await.unwrap();
        v["results"][0].clone()
    }

    /// The names under which header values are sealed.
    pub(super) fn sealed(&self) -> Vec<String> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM ag_secret WHERE name LIKE 'mcp:%' ORDER BY name")
            .unwrap();
        let names = stmt.query_map([], |r| r.get(0)).unwrap();
        names.collect::<rusqlite::Result<_>>().unwrap()
    }

    pub(super) fn value_of(&self, connector: &str, header: &str) -> Option<String> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        secrets::get(&conn, &self.t.ctx.security, &secret_name(connector, header))
            .map(|v| v.expose().to_string())
    }

    pub(super) fn on_chat(&self) -> Vec<Arc<McpServerSpec>> {
        let app = &self.t.ctx;
        app.agent.mcp().for_surface(app, Surface::Chat)
    }

    pub(super) fn keys_on(&self) -> Vec<String> {
        self.on_chat().iter().map(|spec| spec.key.clone()).collect()
    }
}

pub(super) fn names(tools: &Value) -> Vec<&str> {
    let tools = tools.as_array().unwrap().iter();
    tools.map(|t| t["name"].as_str().unwrap()).collect()
}
