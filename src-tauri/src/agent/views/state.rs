//! What the trader picked in a view (a symbol, an interval, a tab), kept with
//! the answer that drew it, so the chat shows the same when it is opened
//! again.
//!
//! Only values are kept: names beginning with `$`, each with a short text, a
//! number, a yes or no, or nothing. They are kept only on a view that an
//! answer of the trader's own conversation drew.

use super::registry::{RefusedState, ViewRefused};
use crate::agent::chat::build::owned_conversation;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};
use serde_json::{Map, Value};
use std::sync::Arc;

const MAX_KEYS: usize = 48;
const MAX_KEY_CHARS: usize = 42;
const MAX_VALUE_CHARS: usize = 200;
const VIEW_ID_CHARS: usize = 12;

const NOT_KEPT: &str = "These values are not ones a view keeps.";

/// Keep `picked` with the view `view` of `user`'s conversation.
pub async fn save(
    app: &Arc<AppState>,
    user: &str,
    conversation: i64,
    view: String,
    picked: Option<&Value>,
) -> std::result::Result<(), ViewRefused> {
    if !is_view_id(&view) {
        return Err(refused(400, NOT_KEPT));
    }
    let owned = owned_conversation(app, conversation, user).await;
    if !matches!(owned, Ok(Some(_))) {
        return Err(refused(404, "That chat is not here."));
    }
    if picked
        .and_then(Value::as_object)
        .is_some_and(|p| p.len() > MAX_KEYS)
    {
        let message = format!("A view keeps at most {MAX_KEYS} picked values.");
        return Err(refused(400, &message));
    }
    let Some(picked) = picked.and_then(checked) else {
        return Err(refused(400, NOT_KEPT));
    };
    let kept = app
        .blocking(move |c| keep(&*c.sqlite.conn()?, conversation, &view, &picked))
        .await;
    match kept {
        Ok(true) => Ok(()),
        // The answer is stored when it ends; the page asks again.
        Ok(false) => Err(refused(404, "That view is not saved in this chat yet.")),
        Err(e) => {
            tracing::error!("The values picked in a view could not be kept: {e}");
            Err(refused(500, "These values could not be kept."))
        }
    }
}

fn refused(status: u16, message: &str) -> ViewRefused {
    ViewRefused {
        status,
        message: message.into(),
        state: RefusedState::Refused,
    }
}

fn is_view_id(view: &str) -> bool {
    view.len() == VIEW_ID_CHARS
        && view
            .chars()
            .all(|char| matches!(char, '0'..='9' | 'a'..='f'))
}

/// The values, when each is one a view keeps.
pub(super) fn checked(picked: &Value) -> Option<Map<String, Value>> {
    let picked = picked.as_object()?;
    let are_kept = picked.iter().all(|(key, value)| {
        is_name(key)
            && match value {
                Value::String(text) => text.chars().count() <= MAX_VALUE_CHARS,
                Value::Null | Value::Bool(_) | Value::Number(_) => true,
                Value::Array(_) | Value::Object(_) => false,
            }
    });
    are_kept.then(|| picked.clone())
}

/// Whether `key` is `$name`.
fn is_name(key: &str) -> bool {
    let Some(name) = key.strip_prefix('$') else {
        return false;
    };
    let is_letter = |char: char| char.is_ascii_alphabetic() || char == '_';
    key.len() <= MAX_KEY_CHARS
        && name.starts_with(is_letter)
        && name
            .chars()
            .all(|char| is_letter(char) || char.is_ascii_digit())
}

/// Write the values on the newest answer that drew the view; false when none
/// did. Two views of one answer share its row, so both are read and written
/// in one transaction.
pub(super) fn keep(
    conn: &Connection,
    conversation: i64,
    view: &str,
    picked: &Map<String, Value>,
) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let rows = {
        let mut found = tx.prepare(
            "SELECT id, notices FROM ag_message
             WHERE conversation_id = ?1 AND role = 'assistant' AND instr(notices, ?2) > 0
             ORDER BY id DESC",
        )?;
        let rows = found.query_map(params![conversation, view], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, notices) in rows {
        if let Some(notices) = with_state(&notices, view, picked) {
            tx.execute(
                "UPDATE ag_message SET notices = ?2 WHERE id = ?1",
                params![id, notices],
            )?;
            tx.commit()?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// The stored entries of an answer with the view's values set, or `None` when
/// it did not draw the view.
fn with_state(notices: &str, view: &str, picked: &Map<String, Value>) -> Option<String> {
    let mut entries: Value = serde_json::from_str(notices).ok()?;
    let drew = |entry: &&mut Value| {
        entry.get("type").and_then(Value::as_str) == Some("ui")
            && entry.get("view").and_then(Value::as_str) == Some(view)
    };
    let entry = entries.as_array_mut()?.iter_mut().find(drew)?;
    let entry = entry.as_object_mut()?;
    entry.insert("state".into(), Value::Object(picked.clone()));
    Some(entries.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::conversations::store::{add_message, create_conversation};
    use crate::agent::tools::testkit::Kit;
    use serde_json::json;

    const VIEW: &str = "0123456789ab";
    const OTHER: &str = "ba9876543210";

    fn view(id: &str) -> Value {
        json!({"type": "ui", "content": "root = Col([])", "view": id})
    }

    /// A chat of `user`'s with one answer for each of `answers`.
    fn chat(kit: &Kit, user: &str, answers: &[Value]) -> i64 {
        let conn = kit.app().sqlite.conn().unwrap();
        let now = kit.app().now();
        let chat = create_conversation(&conn, user, None, "chat", now).unwrap();
        for entries in answers {
            let kept = Some(entries);
            add_message(&conn, chat.id, "assistant", "Drawn.", None, kept, now).unwrap();
        }
        chat.id
    }

    fn notices(kit: &Kit, chat: i64) -> Vec<Value> {
        let conn = kit.app().sqlite.conn().unwrap();
        let mut found = conn
            .prepare("SELECT notices FROM ag_message WHERE conversation_id = ?1 ORDER BY id")
            .unwrap();
        let rows = found
            .query_map([chat], |row| row.get::<_, String>(0))
            .unwrap();
        rows.map(|row| serde_json::from_str(&row.unwrap()).unwrap())
            .collect()
    }

    async fn pick(kit: &Kit, chat: i64, view: &str, picked: Value) -> (u16, String) {
        match save(kit.app(), "trader", chat, view.into(), Some(&picked)).await {
            Ok(()) => (200, String::new()),
            Err(refused) => (refused.status, refused.message),
        }
    }

    /// The view that was picked in, and nothing beside it, keeps the values.
    #[tokio::test]
    async fn picked_values_are_kept_with_their_own_view() {
        let kit = Kit::new();
        let usage = json!({"type": "usage", "input_tokens": 2});
        let drawn = json!([view(OTHER), view(VIEW), usage]);
        let chat = chat(&kit, "trader", &[json!([usage]), drawn]);
        let picked = json!({"$symbol": "INFY", "$days": 30, "$oi": false, "$tab": null});
        assert_eq!(pick(&kit, chat, VIEW, picked.clone()).await.0, 200);
        let mut kept = view(VIEW);
        kept["state"] = picked;
        assert_eq!(
            notices(&kit, chat),
            [json!([usage]), json!([view(OTHER), kept, usage])]
        );
        // A later pick takes the place of the earlier one.
        assert_eq!(pick(&kit, chat, VIEW, json!({})).await.0, 200);
        assert_eq!(notices(&kit, chat)[1][1]["state"], json!({}));
    }

    #[tokio::test]
    async fn only_a_view_of_the_traders_own_chat_keeps_them() {
        let kit = Kit::new();
        let mine = chat(&kit, "trader", &[json!([view(OTHER)])]);
        let theirs = chat(&kit, "someone", &[json!([view(VIEW)])]);
        let picked = json!({"$symbol": "INFY"});
        for (chat, said) in [
            (mine, "That view is not saved in this chat yet."),
            (theirs, "That chat is not here."),
            (9_999, "That chat is not here."),
        ] {
            let refused = pick(&kit, chat, VIEW, picked.clone()).await;
            assert_eq!(refused, (404, said.to_string()));
        }
        assert_eq!(notices(&kit, theirs), [json!([view(VIEW)])]);
    }

    /// A view's own words naming another view's id do not make it that view.
    #[tokio::test]
    async fn an_id_written_in_a_program_is_not_the_view() {
        let kit = Kit::new();
        let mut naming = view(OTHER);
        naming["content"] = json!(format!("root = Col([Text(\"{VIEW}\")])"));
        let chat = chat(&kit, "trader", &[json!([naming])]);
        assert_eq!(pick(&kit, chat, VIEW, json!({"$a": 1})).await.0, 404);
    }

    #[tokio::test]
    async fn what_is_no_picked_value_is_refused() {
        let kit = Kit::new();
        let chat = chat(&kit, "trader", &[json!([view(VIEW)])]);
        let many = |count: usize| {
            let named = (0..count).map(|at| (format!("$v{at}"), json!(at)));
            Value::Object(named.collect())
        };
        let longest = format!("${}", "a".repeat(41));
        for (picked, status) in [
            (json!(null), 400),
            (json!(["$a"]), 400),
            (json!({"symbol": "INFY"}), 400),
            (json!({"$": 1}), 400),
            (json!({"$1a": 1}), 400),
            (json!({"$a-b": 1}), 400),
            (json!({"$a": {"nested": 1}}), 400),
            (json!({"$a": ["INFY"]}), 400),
            (json!({"$a": "x".repeat(201)}), 400),
            (json!({"$a": "x".repeat(200)}), 200),
            (json!({ format!("{longest}a"): 1 }), 400),
            (json!({ longest: 1 }), 200),
            (many(49), 400),
            (many(48), 200),
        ] {
            let (answered, said) = pick(&kit, chat, VIEW, picked.clone()).await;
            assert_eq!(answered, status, "{picked}: {said}");
        }
        for view in [
            "",
            "0123456789",
            "0123456789AB",
            "0123456789abc",
            "../../etc/pw",
        ] {
            assert_eq!(
                pick(&kit, chat, view, json!({"$a": 1})).await.0,
                400,
                "{view}"
            );
        }
    }
}
