//! A provider's shared key and the one server it is sent to.

use super::*;
use crate::agent::contract::model::ModelError;
use crate::agent::models::store::{self, ModelRow, NewModel};
use crate::agent::models::{secrets, service};
use crate::security::Unlocked;
use crate::state::testing::TestCtx;
use serde_json::{json, Value};
use std::result::Result;

const ONE: &str = "https://one.example/v1";
const TWO: &str = "https://two.example/v1";
const LOCAL: &str = "http://127.0.0.1:1234/v1";
const SHARED: &str = "provider:openai_compatible";

fn ctx() -> TestCtx {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    t
}

/// A registration or an edit through the service: the row, or the refusal.
fn save(t: &TestCtx, id: Option<i64>, v: Value) -> Result<Value, (u16, String)> {
    let body = v.as_object().unwrap();
    match id {
        None => service::create(&t.ctx, body),
        Some(id) => service::update(&t.ctx, id, body),
    }
    .map(|v| v["data"].clone())
    .map_err(|r| (r.status, r.message().to_string()))
}

fn server(name: &str, url: &str, key: &str, scope: &str) -> Value {
    json!({"provider_kind": "openai_compatible", "model_name": name, "base_url": url,
           "api_key": key, "api_key_scope": scope})
}

fn listed(t: &TestCtx, id: i64) -> Value {
    let all = service::list(&t.ctx).unwrap();
    let rows = all["data"].as_array().unwrap();
    rows.iter().find(|m| m["id"] == json!(id)).unwrap().clone()
}

/// The key a request to a model carries now.
async fn sent(t: &TestCtx, id: i64) -> Result<Option<String>, ModelError> {
    let model = t.ctx.agent.resolver().resolve(&t.ctx, Some(id)).await?;
    let auth = model.credentials.fetch().await?;
    Ok(auth.key.map(|k| k.expose().to_string()))
}

#[tokio::test]
async fn a_second_server_is_not_sent_the_first_ones_key() {
    let t = ctx();
    let one = save(
        &t,
        None,
        server("one", ONE, "sk-first-server-01", "provider"),
    )
    .unwrap();
    let one = one["id"].as_i64().unwrap();
    let mate = save(
        &t,
        None,
        server("mate", "https://one.example/v2", "", "provider"),
    )
    .unwrap();
    assert_eq!(
        mate["api_key_source"], SHARED,
        "the same server, another path"
    );
    let first = Some("sk-first-server-01".to_string());
    assert_eq!(sent(&t, mate["id"].as_i64().unwrap()).await.unwrap(), first);

    // Another server has no key, says so, and is asked without one.
    let two = save(&t, None, server("two", TWO, "", "provider")).unwrap();
    assert_eq!(
        (two["has_api_key"].clone(), two["api_key_source"].clone()),
        (json!(false), Value::Null)
    );
    let two = two["id"].as_i64().unwrap();
    assert_eq!(sent(&t, two).await.unwrap(), None);

    // Its key cannot take the place of the one the first server's models use.
    let edit = |scope: &str| json!({"api_key": "sk-second-server-2", "api_key_scope": scope});
    let (status, sentence) = save(&t, Some(two), edit("provider")).unwrap_err();
    assert_eq!(status, 400);
    assert!(
        sentence.contains("https://one.example") && sentence.contains("this model only"),
        "{sentence}"
    );
    assert_eq!(sent(&t, one).await.unwrap(), first);
    let refused = save(
        &t,
        None,
        server("three", TWO, "sk-second-server-2", "provider"),
    );
    assert_eq!(refused.unwrap_err().0, 400);
    assert_eq!(
        service::list(&t.ctx).unwrap()["data"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    save(&t, Some(two), edit("model")).unwrap();
    assert_eq!(
        sent(&t, two).await.unwrap().as_deref(),
        Some("sk-second-server-2")
    );
    assert_eq!(sent(&t, one).await.unwrap(), first);
}

/// A model that moves away leaves the shared key behind; alone with it, it
/// may bring the new server's key for every model of the kind.
#[tokio::test]
async fn a_model_that_moves_leaves_the_shared_key_behind() {
    let t = ctx();
    let made = save(
        &t,
        None,
        server("one", ONE, "sk-first-server-01", "provider"),
    )
    .unwrap();
    let id = made["id"].as_i64().unwrap();
    let moved = save(&t, Some(id), json!({ "base_url": TWO })).unwrap();
    assert_eq!(moved["has_api_key"], json!(false));
    assert_eq!(sent(&t, id).await.unwrap(), None);
    save(&t, Some(id), json!({ "base_url": ONE })).unwrap();
    assert_eq!(
        sent(&t, id).await.unwrap().as_deref(),
        Some("sk-first-server-01")
    );
    save(
        &t,
        Some(id),
        json!({"base_url": TWO, "api_key": "sk-second-server-2"}),
    )
    .unwrap();
    assert_eq!(
        sent(&t, id).await.unwrap().as_deref(),
        Some("sk-second-server-2")
    );
}

/// The database as an earlier version left it: the shared key without its
/// server, and `models` as (name, address, own key).
fn before_the_update(t: &TestCtx, models: &[(&str, &str, bool)]) -> Vec<ModelRow> {
    let conn = t.ctx.sqlite.conn().unwrap();
    let rows = models
        .iter()
        .map(|(name, url, own)| {
            let model = NewModel {
                provider_kind: "openai_compatible".into(),
                model_name: name.to_string(),
                display_name: name.to_string(),
                base_url: Some(url.to_string()),
                ..Default::default()
            };
            let row = store::create(&conn, &model, t.ctx.now()).unwrap();
            if *own {
                let name = secrets::model_secret_name(row.id);
                secrets::set(&conn, &t.ctx.security, &name, "sk-own-key-123456").unwrap();
            }
            row
        })
        .collect();
    secrets::set(&conn, &t.ctx.security, SHARED, "sk-shared-key-1234").unwrap();
    conn.execute_batch(
        "ALTER TABLE ag_secret DROP COLUMN server;
         ALTER TABLE ag_provider_model DROP COLUMN key_asked;",
    )
    .unwrap();
    migrate(&conn).unwrap();
    rows
}

#[tokio::test]
async fn a_key_saved_before_belongs_to_the_one_server_its_models_are_at() {
    let t = ctx();
    let rows = before_the_update(
        &t,
        &[("a", ONE, false), ("b", "https://one.example/v2", false)],
    );
    for row in &rows {
        assert_eq!(
            sent(&t, row.id).await.unwrap().as_deref(),
            Some("sk-shared-key-1234")
        );
        assert_eq!(listed(&t, row.id)["api_key_request"], Value::Null);
    }
    let two = save(&t, None, server("two", TWO, "", "provider")).unwrap();
    assert_eq!(
        sent(&t, two["id"].as_i64().unwrap()).await.unwrap(),
        None,
        "a server added later is not sent it"
    );
}

#[tokio::test]
async fn a_key_saved_before_for_several_servers_is_sent_nowhere() {
    let t = ctx();
    let rows = before_the_update(
        &t,
        &[
            ("one", ONE, false),
            ("two", TWO, false),
            ("local", LOCAL, false),
            ("own", "https://three.example/v1", true),
        ],
    );
    let [one, two, local, own] = [0, 1, 2, 3].map(|i: usize| rows[i].id);
    for (id, host) in [(one, "https://one.example"), (two, "https://two.example")] {
        let refused = sent(&t, id).await.unwrap_err();
        assert!(refused.message().contains(host), "{}", refused.message());
        assert_eq!(
            listed(&t, id)["api_key_request"],
            json!(refused.message()),
            "the settings page says what a request is told"
        );
    }
    assert_eq!(
        sent(&t, local).await.unwrap(),
        None,
        "a local server goes on"
    );
    assert_eq!(
        sent(&t, own).await.unwrap().as_deref(),
        Some("sk-own-key-123456")
    );
    // The key given again belongs to that server; the other still asks.
    save(&t, Some(one), json!({"api_key": "sk-first-server-01"})).unwrap();
    assert_eq!(
        sent(&t, one).await.unwrap().as_deref(),
        Some("sk-first-server-01")
    );
    assert_eq!(listed(&t, one)["api_key_request"], Value::Null);
    assert!(sent(&t, two).await.is_err());
    assert_eq!(sent(&t, local).await.unwrap(), None);
    // Removed and added again, a server that needs no key is asked without.
    service::delete(&t.ctx, two).unwrap();
    let two = save(&t, None, server("two", TWO, "", "provider")).unwrap();
    assert_eq!(sent(&t, two["id"].as_i64().unwrap()).await.unwrap(), None);
    // A second run changes nothing.
    let conn = t.ctx.sqlite.conn().unwrap();
    migrate(&conn).unwrap();
    assert_eq!(
        sent(&t, one).await.unwrap().as_deref(),
        Some("sk-first-server-01")
    );
}

#[test]
fn a_server_is_its_scheme_host_and_port() {
    assert_eq!(server_of(ONE).as_deref(), Some("https://one.example"));
    assert_eq!(server_of(LOCAL).as_deref(), Some("http://127.0.0.1:1234"));
    assert_eq!(server_of("not an address"), None);
    assert_eq!(server_of("file:///etc/hosts"), None);
}
