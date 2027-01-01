//! What stays of a connector's permissions when its row is written again:
//! another address keeps what holds a tool back and allows nothing, and
//! every other write keeps them all.

use super::desk::{acme, desk, other_key, Desk, HEADER, OTHER_URL, URL};
use super::permissions::{allowed, listed, permission, reads, runs, tool};
use crate::agent::chatgpt::custody::Began;
use crate::agent::mcp::permissions::{Permission, Permissions};
use crate::agent::mcp::store::{self, Edit};
use crate::agent::models::secrets;
use serde_json::{json, Value};
use std::sync::Barrier;

/// "Acme" with five tools that only read: one the trader blocked, one that
/// asks, one allowed by name and two on the default, which is Allow.
async fn with_settings() -> Desk {
    let d = desk();
    let names = ["blocked", "asking", "allowed", "default", "later"];
    *d.server.tools.lock() = names.map(|n| listed(n, reads())).to_vec();
    d.with_acme().await;
    let set = json!({"permissions": {"blocked": "block", "asking": "ask", "allowed": "allow"}});
    d.patch("acme", set).unwrap();
    assert_eq!(allowed(&d, "acme").await, ["allowed", "default", "later"]);
    d
}

fn at(url: &str) -> Value {
    json!({"title": "Acme", "url": url, "headers": {HEADER: other_key()}})
}

fn permissions(d: &Desk) -> Permissions {
    d.connector("acme").spec.permissions.clone()
}

/// The review of 4e50088e9: a new address forgot a Block, and the first
/// test there allowed everything it listed, the blocked tool among it.
#[tokio::test]
async fn another_address_keeps_what_holds_a_tool_back_and_allows_nothing() {
    // Another server, and another path of the same one.
    for url in [OTHER_URL, "https://192.0.2.10/v2/mcp"] {
        let d = with_settings().await;
        d.edit("acme", at(url)).await.unwrap();
        let held = permissions(&d);
        assert_eq!(held.default, Permission::Allow);
        assert_eq!(held.own.len(), 2);
        assert_eq!(held.chosen("blocked"), Permission::Block);
        assert_eq!(held.chosen("asking"), Permission::Ask);
        assert!(held.accepted.is_empty());

        // The new server lists the blocked tool only later.
        let tools: Vec<Value> = d.server.tools.lock().drain(..).collect();
        *d.server.tools.lock() = tools[1..].to_vec();
        let told = d.test("acme").await;
        d.switch("acme", true).unwrap();
        let message = told["message"].as_str().unwrap();
        assert!(message.contains("Not allowed yet, or changed since you allowed them: 3."));
        assert!(allowed(&d, "acme").await.is_empty());
        for name in ["asking", "allowed", "default", "later"] {
            assert_eq!(permission(&d, name), "ask", "{}", name);
            assert!(!runs(&d, name).await, "{}", name);
        }
        assert_eq!(tool(&d, "acme", "default")["review"], "new");

        // Once the trader allows them there, they run; the block holds.
        d.patch("acme", json!({"default_permission": "allow"}))
            .unwrap();
        *d.server.tools.lock() = tools;
        d.test("acme").await;
        assert_eq!(permission(&d, "blocked"), "block");
        assert_eq!(allowed(&d, "acme").await, ["allowed", "default", "later"]);
    }
}

/// There and back again: the old address is a new one too.
#[tokio::test]
async fn going_back_to_the_old_address_allows_nothing_by_itself() {
    let d = with_settings().await;
    for url in [OTHER_URL, URL] {
        d.edit("acme", at(url)).await.unwrap();
        d.test("acme").await;
        d.switch("acme", true).unwrap();
    }
    assert!(allowed(&d, "acme").await.is_empty());
    assert_eq!(permission(&d, "blocked"), "block");
}

/// Settings that could not be read ask at the new address as well.
#[tokio::test]
async fn unreadable_settings_still_ask_at_another_address() {
    let d = with_settings().await;
    let conn = d.t.ctx.sqlite.conn().unwrap();
    conn.execute(
        "UPDATE ag_mcp_server SET tool_permissions = 'x' WHERE key = 'acme'",
        [],
    )
    .unwrap();
    drop(conn);
    d.t.ctx.agent.mcp().reload();
    d.edit("acme", at(OTHER_URL)).await.unwrap();
    assert_eq!(permissions(&d).default, Permission::Ask);
}

/// Off and on, an edit or other headers at the same address, a test that
/// fails, one that passes, and an account reset: each writes the row, and
/// none of them touches what a tool may do.
#[tokio::test]
async fn every_other_write_keeps_the_settings() {
    let d = with_settings().await;
    let set = permissions(&d);
    assert_eq!(set.accepted.len(), 5);

    d.switch("acme", false).unwrap();
    d.switch("acme", true).unwrap();
    assert_eq!(permissions(&d), set, "off and on");

    let edit = json!({"title": "Notes", "url": URL, "headers": {HEADER: true}});
    d.edit("acme", edit).await.unwrap();
    assert_eq!(permissions(&d), set, "an edit");

    let none = json!({"auth_method": "none"});
    d.change_auth("acme", none).await.unwrap();
    assert_eq!(permissions(&d), set, "other headers");

    d.test("acme").await;
    assert_eq!(permissions(&d), set, "a test that passes");
    let tools: Vec<Value> = d.server.tools.lock().drain(..).collect();
    *d.server.tools.lock() = vec![listed("other", reads())];
    d.test("acme").await;
    assert_eq!(permissions(&d), set, "a test that lists other tools");
    *d.server.tools.lock() = tools;

    let key = json!({"auth_method": "header", "headers": acme()["headers"]});
    d.change_auth("acme", key).await.unwrap();
    d.switch("acme", true).unwrap();
    let conn = d.t.ctx.sqlite.conn().unwrap();
    secrets::wipe(&conn).unwrap();
    drop(conn);
    d.t.ctx.agent.mcp().reload();
    assert!(!d.connector("acme").enabled);
    assert_eq!(permissions(&d), set, "an account reset");
}

/// A connector added again under the name of a deleted one is a new one: it
/// has nothing of the old one's settings, and its own list is accepted.
#[tokio::test]
async fn a_deleted_connector_leaves_no_setting_behind() {
    let d = with_settings().await;
    crate::agent::mcp::manage::delete(&d.t.ctx, "acme").unwrap();
    d.with_acme().await;
    assert!(permissions(&d).own.is_empty());
}

fn move_to(d: &Desk, version: store::Version) -> Edit {
    let row = d.connector("acme").row.unwrap();
    Edit {
        version,
        title: row.title,
        url: OTHER_URL.into(),
        description: row.description,
        use_for: row.use_for,
        headers: Vec::new(),
        auth: None,
        proven: None,
    }
}

/// Of two edits begun on the same connector one is saved; the other is
/// refused and changes nothing.
#[tokio::test]
async fn the_second_of_two_edits_is_refused_and_keeps_the_settings() {
    let d = with_settings().await;
    let edit = move_to(&d, d.connector("acme").spec.version);
    store::update(&d.t.ctx, Began::now(&d.t.ctx), "acme", &edit).unwrap();
    d.test("acme").await;
    d.patch("acme", json!({"permissions": {"default": "allow"}}))
        .unwrap();
    let set = permissions(&d);
    let refused = store::update(&d.t.ctx, Began::now(&d.t.ctx), "acme", &edit).unwrap_err();
    assert_eq!(refused.status, 409);
    assert_eq!(permissions(&d), set);
}

/// A block and a move at the same moment: a block that was answered as
/// saved is there afterwards, whichever came first. Two blocks at once are
/// both there.
#[tokio::test]
async fn a_block_saved_during_another_change_is_kept() {
    for _ in 0..4 {
        let d = with_settings().await;
        let edit = move_to(&d, d.connector("acme").spec.version);
        let together = Barrier::new(3);
        let block = |name: &str| {
            together.wait();
            d.patch("acme", json!({"permissions": {name: "block"}}))
                .is_ok()
        };
        let saved = std::thread::scope(|s| {
            let first = s.spawn(|| block("default"));
            let second = s.spawn(|| block("later"));
            together.wait();
            store::update(&d.t.ctx, Began::now(&d.t.ctx), "acme", &edit).unwrap();
            [first.join().unwrap(), second.join().unwrap()]
        });
        let held = permissions(&d);
        assert_eq!(held.chosen("blocked"), Permission::Block);
        for (name, saved) in ["default", "later"].into_iter().zip(saved) {
            let blocked = held.chosen(name) == Permission::Block;
            assert_eq!(blocked, saved, "{}", name);
        }
    }
}
