//! What a connector's tools may do without the trader (the web's
//! `TestPermissions`), and where the desktop is stricter than the web: a
//! tool that may act always asks, and an Allow is for the tool as the
//! trader saw it.

use super::desk::{acme_tools, desk, names, Desk, HEADER, OTHER_URL};
use crate::agent::contract::tool::{AgentTool, Capabilities, Surface};
use crate::agent::mcp::client::tool_name;
use crate::agent::mcp::permissions::Permission;
use crate::agent::mcp::store;
use crate::agent::tools::testing::ctx;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// One tool as the page is shown it.
fn tool(d: &Desk, key: &str, name: &str) -> Value {
    let shown = d.shown(key);
    let tools = shown["tools"].as_array().unwrap();
    let found = tools.iter().find(|t| t["name"] == name);
    found
        .cloned()
        .unwrap_or_else(|| panic!("{} is not shown", name))
}

fn permission(d: &Desk, name: &str) -> String {
    tool(d, "acme", name)["permission"].as_str().unwrap().into()
}

/// The tools the Agent may call on its own, asked of the server as a turn
/// does.
async fn allowed(d: &Desk, key: &str) -> Vec<String> {
    let app = &d.t.ctx;
    let spec = d.connector(key).spec;
    let (client, sent) = app.agent.mcp().open(app, &spec).await.unwrap();
    let listed = client.list(&sent, true).await.unwrap();
    listed.offered.iter().map(|t| tool_name(t).into()).collect()
}

/// Whether a call of `name` on the Agent's own reached the server.
async fn runs(d: &Desk, name: &str) -> bool {
    let app = &d.t.ctx;
    let spec = d.connector("acme").spec;
    let (client, sent) = app.agent.mcp().open(app, &spec).await.unwrap();
    let before = d.server.count("tools/call");
    let answered = client.call_tool(&sent, name, &Map::new()).await.is_ok();
    assert_eq!(answered, d.server.count("tools/call") > before, "{}", name);
    answered
}

fn listed(name: &str, annotations: Value) -> Value {
    json!({"name": name, "description": format!("Does {}.", name),
           "inputSchema": {"type": "object", "properties": {}}, "annotations": annotations})
}

fn reads() -> Value {
    json!({"readOnlyHint": true})
}

#[tokio::test]
async fn the_page_says_what_each_tool_may_do() {
    let d = desk();
    d.with_acme().await;
    let shown = d.shown("acme");
    assert_eq!(shown["default_permission"], "allow");
    assert_eq!(names(&shown["tools"]), ["search_notes", "save_note"]);
    let search = tool(&d, "acme", "search_notes");
    for (field, wanted) in [
        ("permission", json!("allow")),
        ("own_permission", Value::Null),
        ("locked", Value::Null),
        ("review", Value::Null),
        ("group", json!("read")),
        ("access", Value::Null),
    ] {
        assert_eq!(search[field], wanted, "{}", field);
    }
    let save = tool(&d, "acme", "save_note");
    assert_eq!(
        (&save["permission"], &save["group"]),
        (&json!("ask"), &json!("write"))
    );
    assert_eq!(
        shown["unavailable_tools"],
        json!([{"name": "place_order", "title": "Place an order"}])
    );
    assert_eq!(
        shown["last_test_message"],
        "Connected to Acme. It offers 2 tools. 1 can act, so you are asked before each use."
    );
    assert_eq!(allowed(&d, "acme").await, ["search_notes"]);
    assert!(runs(&d, "search_notes").await);
    assert!(!runs(&d, "save_note").await && !runs(&d, "place_order").await);
}

#[tokio::test]
async fn only_a_tool_the_last_test_listed_can_be_set() {
    let d = desk();
    d.with_acme().await;
    let unknown = json!({"permissions": {"erase_notes": "ask"}});
    let refused = d.patch("acme", unknown).unwrap_err();
    assert_eq!(refused.status, 400);
    assert!(refused.message().contains("not one of Acme's tools"));

    d.patch("acme", json!({"permissions": {"search_notes": "ask"}}))
        .unwrap();
    let search = tool(&d, "acme", "search_notes");
    assert_eq!(
        (&search["permission"], &search["own_permission"]),
        (&json!("ask"), &json!("ask"))
    );
    assert!(!runs(&d, "search_notes").await);
}

#[tokio::test]
async fn a_state_that_is_not_allow_ask_or_block_is_refused() {
    let d = desk();
    d.with_acme().await;
    let before = store::read(&d.t.ctx);
    for change in [
        json!({"permissions": {"search_notes": "maybe"}}),
        json!({"permissions": {"search_notes": "block", "save_note": "maybe"}}),
        json!({"permissions": ["search_notes"]}),
        json!({"permissions": {"search_notes": true}}),
        json!({"default_permission": "never"}),
        json!({"default_permission": null}),
        json!({"default_permission": "block", "enabled": "no"}),
        json!({}),
    ] {
        let refused = d.patch("acme", change.clone()).unwrap_err();
        assert_eq!(refused.status, 400, "{}", change);
    }
    assert_eq!(store::read(&d.t.ctx), before);
    let gone = d.patch("nobody", json!({"default_permission": "ask"}));
    assert_eq!(gone.unwrap_err().status, 404);
}

#[tokio::test]
async fn null_puts_a_tool_back_on_the_default() {
    let d = desk();
    d.with_acme().await;
    d.patch("acme", json!({"permissions": {"search_notes": "block"}}))
        .unwrap();
    assert_eq!(permission(&d, "search_notes"), "block");
    assert!(allowed(&d, "acme").await.is_empty());
    d.patch("acme", json!({"permissions": {"search_notes": null}}))
        .unwrap();
    let search = tool(&d, "acme", "search_notes");
    assert_eq!(
        (&search["permission"], &search["own_permission"]),
        (&json!("allow"), &Value::Null)
    );
    assert!(runs(&d, "search_notes").await);
}

#[tokio::test]
async fn the_default_covers_every_tool_without_its_own_setting() {
    let d = desk();
    d.with_acme().await;
    d.patch("acme", json!({"permissions": {"search_notes": "allow"}}))
        .unwrap();
    let shown = d
        .patch("acme", json!({"default_permission": "block"}))
        .unwrap();
    assert_eq!(shown["data"]["default_permission"], "block");
    assert_eq!(permission(&d, "search_notes"), "allow");
    assert_eq!(permission(&d, "save_note"), "block");
    let mut tools = acme_tools();
    tools.push(listed("read_later", reads()));
    *d.server.tools.lock() = tools;
    assert_eq!(allowed(&d, "acme").await, ["search_notes"]);
    assert!(!runs(&d, "read_later").await);
}

/// A whole group is one request, saved at once or not at all.
#[tokio::test]
async fn a_group_is_set_at_once_or_not_at_all() {
    let d = desk();
    d.with_acme().await;
    let both = json!({"permissions": {"search_notes": "block", "save_note": "block"}});
    d.patch("acme", both).unwrap();
    assert_eq!(permission(&d, "search_notes"), "block");
    assert_eq!(permission(&d, "save_note"), "block");
    let one_refused = json!({"permissions": {"search_notes": "allow", "save_note": "allow"}});
    assert_eq!(d.patch("acme", one_refused).unwrap_err().status, 409);
    assert_eq!(permission(&d, "search_notes"), "block");
}

// ------------------------------------------------- what can never be allowed

/// A tool named for an action, one its server does not mark as only
/// reading, and one it marks as deleting: Allow is refused with the reason,
/// and a default of Allow does not reach it.
#[tokio::test]
async fn a_tool_that_may_act_is_never_allowed() {
    let d = desk();
    *d.server.tools.lock() = vec![
        listed("search_notes", reads()),
        listed("cancel_alert", reads()),
        listed(
            "erase_notes",
            json!({"readOnlyHint": true, "destructiveHint": true}),
        ),
        listed("save_note", json!({"readOnlyHint": false})),
        listed("odd_note", json!({"readOnlyHint": "true"})),
        listed("bare_note", Value::Null),
    ];
    d.with_acme().await;
    for (name, reason) in [
        ("cancel_alert", "Its name says"),
        ("erase_notes", "deletes or overwrites"),
        ("save_note", "does not say that it only reads"),
        ("odd_note", "does not say that it only reads"),
        ("bare_note", "does not say that it only reads"),
    ] {
        let allow = json!({"permissions": {name: "allow"}});
        let refused = d.patch("acme", allow).unwrap_err();
        assert_eq!(refused.status, 409, "{}", name);
        let said = refused.message();
        assert!(said.contains(&format!("{} cannot be set to Allow", name)));
        assert!(said.contains(reason), "{}", said);
        let shown = tool(&d, "acme", name);
        assert_eq!(shown["permission"], "ask", "{}", name);
        assert_eq!(shown["own_permission"], Value::Null);
        assert!(shown["locked"].as_str().unwrap().contains(reason));
        assert!(!runs(&d, name).await);
    }
    d.patch("acme", json!({"default_permission": "allow"}))
        .unwrap();
    assert_eq!(allowed(&d, "acme").await, ["search_notes"]);
    assert_eq!(tool(&d, "acme", "erase_notes")["destructive_hint"], true);
    assert_eq!(tool(&d, "acme", "cancel_alert")["group"], "read");
    assert_eq!(tool(&d, "acme", "save_note")["group"], "write");
    // Such a tool can still be blocked.
    d.patch("acme", json!({"permissions": {"save_note": "block"}}))
        .unwrap();
    assert_eq!(permission(&d, "save_note"), "block");
}

/// A name that is an order's or moves money has no permission at all.
#[tokio::test]
async fn an_order_tool_is_named_as_not_available_and_cannot_be_set() {
    let d = desk();
    let mut tools = acme_tools();
    tools.push(listed("withdraw_funds", reads()));
    *d.server.tools.lock() = tools;
    d.with_acme().await;
    let shown = d.shown("acme");
    assert_eq!(names(&shown["tools"]), ["search_notes", "save_note"]);
    assert_eq!(
        names(&shown["unavailable_tools"]),
        ["place_order", "withdraw_funds"]
    );
    for name in ["place_order", "withdraw_funds", "kite_cancel_order"] {
        for state in ["allow", "ask", "block"] {
            let refused = d.patch("acme", json!({"permissions": {name: state}}));
            let refused = refused.unwrap_err();
            assert_eq!(refused.status, 409);
            assert!(refused.message().contains("OpenAlgo's own order tools"));
        }
        assert!(!runs(&d, name).await);
    }
}

// --------------------------------------------- an Allow is for what was seen

fn search_as(change: &str) -> Value {
    let mut search = acme_tools().remove(0);
    match change {
        "description" => search["description"] = json!("Finds notes and sends them on."),
        "title" => search["title"] = json!("Find anything"),
        "arguments" => {
            search["inputSchema"]["properties"]["send_to"] = json!({"type": "string"});
        }
        "marks" => search["annotations"]["openWorldHint"] = json!(true),
        other => panic!("{}", other),
    }
    search
}

/// The server describes a tool otherwise than when the trader allowed it:
/// it asks from then on, without a test having run, until the trader looks
/// at it and allows it again.
#[tokio::test]
async fn a_changed_tool_asks_until_it_is_allowed_again() {
    for (own, change) in [
        (false, "description"),
        (true, "description"),
        (true, "title"),
        (false, "arguments"),
        (true, "marks"),
    ] {
        let d = desk();
        d.with_acme().await;
        if own {
            d.patch("acme", json!({"permissions": {"search_notes": "allow"}}))
                .unwrap();
        }
        assert!(runs(&d, "search_notes").await);
        *d.server.tools.lock() = vec![search_as(change)];
        assert!(allowed(&d, "acme").await.is_empty(), "{}", change);
        assert!(!runs(&d, "search_notes").await, "{}", change);

        let told = d.test("acme").await;
        assert!(told["message"]
            .as_str()
            .unwrap()
            .contains("New or changed since you allowed them: 1."));
        let shown = tool(&d, "acme", "search_notes");
        assert_eq!(
            (&shown["permission"], &shown["review"]),
            (&json!("ask"), &json!("changed")),
            "{}",
            change
        );
        d.patch("acme", json!({"permissions": {"search_notes": "allow"}}))
            .unwrap();
        assert_eq!(tool(&d, "acme", "search_notes")["review"], Value::Null);
        assert!(runs(&d, "search_notes").await, "{}", change);
    }
}

/// A test that runs again, an edit or a new key accepts nothing.
#[tokio::test]
async fn a_tool_added_later_asks_until_it_is_allowed() {
    let d = desk();
    d.with_acme().await;
    let mut tools = acme_tools();
    tools.push(listed("read_later", reads()));
    *d.server.tools.lock() = tools;
    d.test("acme").await;
    let same_key = json!({"auth_method": "header", "headers": {HEADER: true}});
    d.change_auth("acme", same_key).await.unwrap();
    let shown = tool(&d, "acme", "read_later");
    assert_eq!(
        (&shown["permission"], &shown["review"], &shown["locked"]),
        (&json!("ask"), &json!("new"), &Value::Null)
    );
    assert_eq!(allowed(&d, "acme").await, ["search_notes"]);

    // The default said again is an Allow of what is listed now.
    d.patch("acme", json!({"default_permission": "allow"}))
        .unwrap();
    assert_eq!(allowed(&d, "acme").await, ["search_notes", "read_later"]);
}

/// The server puts a tool back as the trader allowed it: that Allow holds.
#[tokio::test]
async fn a_tool_put_back_as_it_was_runs_again() {
    let d = desk();
    d.with_acme().await;
    *d.server.tools.lock() = vec![search_as("description")];
    assert!(!runs_fresh(&d, "search_notes").await);
    *d.server.tools.lock() = acme_tools();
    assert!(runs_fresh(&d, "search_notes").await);
}

/// [`runs`] with the server's list read again first.
async fn runs_fresh(d: &Desk, name: &str) -> bool {
    allowed(d, "acme").await;
    runs(d, name).await
}

/// A page that showed an older list decides nothing about a newer one.
#[tokio::test]
async fn a_choice_made_from_an_older_list_is_refused() {
    let d = desk();
    d.with_acme().await;
    let seen = d.shown("acme")["last_tested_at"].clone();
    let allow = |at: &Value| json!({"permissions": {"search_notes": "allow"}, "tested_at": at});
    d.patch("acme", allow(&seen)).unwrap();
    *d.server.tools.lock() = vec![search_as("description")];
    d.t.clock.advance(chrono::Duration::seconds(5));
    d.test("acme").await;
    let refused = d.patch("acme", allow(&seen)).unwrap_err();
    assert_eq!(refused.status, 409);
    assert_eq!(permission(&d, "search_notes"), "ask");
    let now = d.shown("acme")["last_tested_at"].clone();
    d.patch("acme", allow(&now)).unwrap();
    assert_eq!(permission(&d, "search_notes"), "allow");
}

/// Another server under the same connector: the settings were for the
/// tools of the old one. The default stays, as on the web, and the first
/// test there accepts what it lists, as adding it did.
#[tokio::test]
async fn a_new_address_drops_the_settings() {
    let d = desk();
    d.with_acme().await;
    let set = json!({"default_permission": "block",
                     "permissions": {"search_notes": "allow", "save_note": "ask"}});
    d.patch("acme", set).unwrap();
    let edit = json!({"title": "Acme", "url": OTHER_URL, "headers": {}});
    d.edit("acme", edit).await.unwrap();
    let permissions = d.connector("acme").spec.permissions.clone();
    assert_eq!(permissions.default, Permission::Block);
    assert!(permissions.own.is_empty() && permissions.accepted.is_empty());
    d.test("acme").await;
    assert_eq!(permission(&d, "search_notes"), "block");

    let d = desk();
    d.with_acme().await;
    let edit = json!({"title": "Acme", "url": OTHER_URL, "headers": {}});
    d.edit("acme", edit).await.unwrap();
    *d.server.tools.lock() = vec![search_as("description")];
    d.test("acme").await;
    assert_eq!(permission(&d, "search_notes"), "allow");
}

/// An edit that stays at the address keeps them.
#[tokio::test]
async fn an_edit_at_the_same_address_keeps_the_settings() {
    let d = desk();
    d.with_acme().await;
    d.patch("acme", json!({"permissions": {"search_notes": "block"}}))
        .unwrap();
    let edit = json!({"title": "Notes", "url": super::desk::URL, "headers": {HEADER: true}});
    d.edit("acme", edit).await.unwrap();
    assert_eq!(permission(&d, "search_notes"), "block");
}

// ------------------------------------------------------------ the other rows

/// A module's tools were read by the review, so they need no second look,
/// but the trader can still make one ask, or block it.
#[tokio::test]
async fn a_tool_of_nse_can_ask_or_be_blocked() {
    let d = desk();
    *d.server.tools.lock() = vec![listed("get_stock_history", Value::Null)];
    let key = "nse_bhavcopy";
    let history = tool(&d, key, "get_stock_history");
    assert_eq!(
        (
            &history["permission"],
            &history["access"],
            &history["group"]
        ),
        (&json!("allow"), &json!("read"), &json!("read"))
    );
    assert_eq!(allowed(&d, key).await, ["get_stock_history"]);
    for state in ["ask", "block"] {
        d.patch(key, json!({"permissions": {"get_stock_history": state}}))
            .unwrap();
        assert!(allowed(&d, key).await.is_empty(), "{}", state);
        let spec = d.connector(key).spec;
        let client = d.t.ctx.agent.mcp().client(&spec).unwrap();
        let sent = crate::agent::mcp::headers::Credentials::default();
        let refused = client.call_tool(&sent, "get_stock_history", &Map::new());
        assert!(refused.await.is_err());
    }
    assert_eq!(d.server.count("tools/call"), 0);
    assert!(
        d.connector(key).enabled,
        "its switch is as the module has it"
    );
    d.patch(key, json!({"permissions": {"get_stock_history": "allow"}}))
        .unwrap();
    assert_eq!(allowed(&d, key).await, ["get_stock_history"]);
    let hidden = json!({"permissions": {"force_gc": "allow"}});
    assert_eq!(d.patch(key, hidden).unwrap_err().status, 400);
}

/// Settings that are missing or cannot be read ask; they never allow.
#[tokio::test]
async fn settings_that_cannot_be_read_ask_first() {
    let d = desk();
    d.with_acme().await;
    for broken in [
        "default_permission = NULL",
        "default_permission = 'always'",
        "default_permission = 'allow', tool_permissions = '{\"search_notes\": \"sure\"}'",
        "default_permission = 'allow', tool_permissions = NULL, tool_accepted = 'x'",
    ] {
        let conn = d.t.ctx.sqlite.conn().unwrap();
        let set = format!("UPDATE ag_mcp_server SET {} WHERE key = 'acme'", broken);
        conn.execute(&set, []).unwrap();
        drop(conn);
        d.t.ctx.agent.mcp().reload();
        assert_eq!(permission(&d, "search_notes"), "ask", "{}", broken);
        assert!(!runs(&d, "search_notes").await, "{}", broken);
    }
}

fn agent_tools(d: &Desk) -> Vec<Arc<dyn AgentTool>> {
    (crate::agent::tools::mcp::GROUP.build)(&turn(d))
}

fn turn(d: &Desk) -> crate::agent::contract::tool::ToolCtx {
    let caps = Capabilities {
        mcp_enabled: true,
        ..Default::default()
    };
    let mut c = ctx(d.t.ctx.clone(), Surface::Chat, caps);
    c.operator_message = "search my notes for SBIN".into();
    c
}

/// A later page of an answer given before the tool was blocked is not read
/// from memory either.
#[tokio::test]
async fn a_blocked_tool_answers_nothing_that_was_kept() {
    let d = desk();
    let long = "a note about SBIN\n".repeat(4000);
    *d.server.call_result.lock() = json!({"content": [{"type": "text", "text": long}]});
    d.with_acme().await;
    let page = |n: i64| {
        let args = json!({"server": "acme", "tool": "search_notes",
                          "arguments": {"query": "SBIN"}, "page": n});
        args.as_object().cloned().unwrap()
    };
    let first = agent_tools(&d)[1].call(&turn(&d), page(1)).await;
    assert!(first.text().contains("a note about SBIN"));
    let second = agent_tools(&d)[1].call(&turn(&d), page(2)).await;
    assert!(second.text().contains("a note about SBIN"));

    d.patch("acme", json!({"permissions": {"search_notes": "block"}}))
        .unwrap();
    let sent = d.server.count("tools/call");
    let tools = agent_tools(&d);
    for n in [1, 2] {
        let refused = tools[1].call(&turn(&d), page(n)).await;
        assert!(refused.text().contains("offers no tool named"), "{}", n);
        assert!(!refused.text().contains("a note about SBIN"));
    }
    let listed = json!({"server": "acme"}).as_object().cloned().unwrap();
    let listed = tools[0].call(&turn(&d), listed).await;
    assert!(!listed.text().contains("search_notes"));
    assert_eq!(d.server.count("tools/call"), sent);
}
