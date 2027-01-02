//! The fake engine in the place of Claude Code, for tests of everything
//! around an engine: found by the path a trader gives, asked for its version
//! and its sign-in, tested, and answering chats in Claude Code's lines.

use super::claude::SPEC;
use super::owner::Setting;
use super::programs::tests::{programs_in, surroundings, Fake};
use super::{rows, standing, store};
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;

pub(crate) struct Desk {
    pub fake: Fake,
    home: tempfile::TempDir,
}

/// Everything the program does: what it is asked beside answering, and
/// `steps` for an answer.
fn plan(steps: &Value) -> Value {
    json!({
        "--version": [{"say": "2.1.300 (Claude Code)"}],
        "auth": [{"say_json": {"loggedIn": true, "email": "a@example.com",
            "authMethod": "claude.ai"}}],
        "*": steps,
    })
}

impl Desk {
    pub fn new(app: &AppState, steps: &Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().as_os_str();
        let fake = Fake::new("claude", plan(steps));
        let mut here = surroundings(&[("HOME", home), ("USERPROFILE", home)]);
        here.system = root.path().to_path_buf();
        app.agent.engines().set(Setting {
            programs: programs_in(root.path()),
            here,
            specs: &[&SPEC],
        });
        let path = fake.path.to_str().unwrap();
        let conn = app.sqlite.conn().unwrap();
        store::give_path(&conn, SPEC.kind, Some(path), app.now()).unwrap();
        Self { fake, home: root }
    }

    /// Put it where its maker installs it, too: the first place looked in
    /// once the trader gives no path.
    pub fn is_installed(&self) -> std::path::PathBuf {
        let folder = self.home.path().join(".local").join("bin");
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join(self.fake.path.file_name().unwrap());
        std::fs::copy(&self.fake.path, &program).unwrap();
        let plan = |program: &std::path::Path| {
            let mut file = program.as_os_str().to_owned();
            file.push(".plan");
            file
        };
        std::fs::copy(plan(&self.fake.path), plan(&program)).unwrap();
        program
    }

    /// An administrator sets rules for it on this computer.
    pub fn is_managed(&self) {
        let file = self.home.path().join(SPEC.managed.files[0]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{}").unwrap();
    }

    /// How it answers from now on.
    pub fn answers(&self, steps: &Value) {
        self.fake.will(plan(steps));
    }

    /// What it does for `asked` from now on, `"--version"` or `"auth"`.
    pub fn says(&self, asked: &str, steps: Value) {
        let mut all = plan(&json!([]));
        all[asked] = steps;
        self.fake.will(all);
    }

    /// As after a passed safety test, with its default model among the
    /// trader's: that model's row.
    pub async fn passes(&self, app: &Arc<AppState>) -> i64 {
        app.agent.engines().known.forget();
        let (ready, _) = standing::found(app, &SPEC).await.unwrap();
        let conn = app.sqlite.conn().unwrap();
        store::confined(&conn, SPEC.kind, &ready.fingerprint, true, app.now()).unwrap();
        let about = rows::about(SPEC.kind).unwrap();
        rows::add(&conn, about, None, app.now()).unwrap().id
    }

    pub fn is_on(&self, app: &AppState) -> bool {
        let conn = app.sqlite.conn().unwrap();
        store::read(&conn, SPEC.kind).unwrap().enabled
    }

    /// What it was started with and told, in order, each as `args` and the
    /// text of the question.
    pub fn heard(&self) -> Vec<(Vec<String>, String)> {
        let mut file = self.fake.path.clone().into_os_string();
        file.push(".heard");
        let notes = std::fs::read_to_string(file).unwrap_or_default();
        let read = |note: &str| {
            let note: Value = serde_json::from_str(note).unwrap();
            let line: Value = serde_json::from_str(note["line"].as_str().unwrap()).unwrap();
            let args = serde_json::from_value(note["args"].clone()).unwrap();
            (args, line["message"]["content"].to_string())
        };
        notes.lines().map(read).collect()
    }

    /// The same program put there again, as an update does.
    pub fn is_replaced(&self) {
        let path = &self.fake.path;
        let new = path.with_extension("new");
        std::fs::copy(path, &new).unwrap();
        let file = std::fs::File::options().write(true).open(&new).unwrap();
        let time = file.metadata().unwrap().modified().unwrap();
        let later = time + std::time::Duration::from_secs(60);
        file.set_modified(later).unwrap();
        drop(file);
        std::fs::rename(&new, path).unwrap();
    }
}

/// Its first line, with the tools the bridge really listed.
pub(crate) fn init() -> Value {
    json!({"say_tools": {
        "type": "system", "subtype": "init", "session_id": "s-1",
        "tools": ["$TOOLS"],
        "mcp_servers": [{"name": "$SERVER", "status": "connected"}],
    }})
}

/// What it writes in its answer.
pub(crate) fn text(text: &str) -> Value {
    json!({"say_json": {"type": "assistant", "message": {"content": [
        {"type": "text", "text": text},
    ]}}})
}

/// The line that it uses a tool, `name` as it has it.
pub(crate) fn uses(name: &str) -> Value {
    json!({"say_tools": {"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": "c1", "name": name, "input": {}},
    ]}}})
}

/// A call of one of OpenAlgo's tools, waited for.
pub(crate) fn calls(tool: &str, args: Value) -> [Value; 3] {
    [
        uses(&format!("mcp__$SERVER__{tool}")),
        json!({"ask": {"name": tool, "arguments": args}}),
        json!({"say_json": {"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "c1", "content": "answered"},
        ]}}}),
    ]
}

/// Its last line, and its end once nobody writes to it any more.
pub(crate) fn done() -> [Value; 2] {
    [
        json!({"say_json": {"type": "result", "is_error": false,
            "usage": {"input_tokens": 20, "output_tokens": 3}}}),
        json!("read_rest"),
    ]
}

/// An answer from its start to its end, with `steps` in between.
pub(crate) fn answer(steps: impl IntoIterator<Item = Value>) -> Value {
    let mut all = vec![json!({"hear": 1}), json!("start_tools"), init()];
    all.extend(steps);
    all.extend(done());
    Value::Array(all)
}
