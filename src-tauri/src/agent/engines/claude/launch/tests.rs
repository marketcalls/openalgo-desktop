use super::*;
use crate::agent::engines::bridge::tests::open;
use crate::agent::engines::claude::SPEC;
use crate::agent::engines::programs::tests::{programs_in, surroundings};

struct Written {
    args: Vec<String>,
    home: std::path::PathBuf,
    mcp: Value,
    settings: Value,
    system: String,
    names: Vec<String>,
}

async fn start(question: Question) -> Written {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let programs = programs_in(root.path());
    let room = programs.room(programs.place().unwrap(), Some("chat 1".into()));
    let room = room.await.unwrap();
    let (bridge, _asked) = open().await;
    let here = surroundings(&[
        ("HOME", home.as_os_str()),
        ("CLAUDE_CONFIG_DIR", "/elsewhere".as_ref()),
    ]);
    let started = Claude.start(&Given {
        spec: &SPEC,
        question: &question,
        mount: bridge.mount(),
        bridge: bridge.launch(programs.app(), None),
        folders: room.folders().unwrap(),
        here: &here,
    });
    let args: Vec<String> = started
        .unwrap()
        .args
        .into_iter()
        .map(|arg| arg.into_string().unwrap())
        .collect();
    let read = |name: &str| {
        let at = args.iter().position(|a| a == name).unwrap();
        std::fs::read_to_string(&args[at + 1]).unwrap()
    };
    Written {
        home,
        mcp: serde_json::from_str(&read("--mcp-config")).unwrap(),
        settings: serde_json::from_str(&read("--settings")).unwrap(),
        system: read("--append-system-prompt-file"),
        names: bridge.mount().names(),
        args,
    }
}

fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    let at = args.iter().position(|a| a == name);
    &args[at.unwrap_or_else(|| panic!("no {name}")) + 1]
}

/// Every switch that keeps it in, each with what it is for. The list is
/// written out here so that none goes unnoticed.
#[tokio::test]
async fn it_is_started_with_everything_of_its_own_off() {
    let started = start(Question {
        text: "How is SBIN?".into(),
        system: "You help a trader.".into(),
        ..Question::default()
    })
    .await;
    let args = &started.args;
    assert_eq!(after(args, "--tools"), "");
    assert_eq!(after(args, "--permission-mode"), "default");
    assert_eq!(after(args, "--permission-prompts"), "none");
    for alone in [
        "--restricted",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-chrome",
        "--include-hook-events",
    ] {
        assert!(args.iter().any(|a| a == alone), "{alone}");
    }
    assert_eq!(after(args, "--allowedTools"), started.names.join(","));
    let settings = &started.settings;
    for on in [
        "disableAllHooks",
        "disableSkillShellExecution",
        "disableClaudeAiConnectors",
        "disableBundledSkills",
        "disableAgentView",
    ] {
        assert_eq!(settings[on], true, "{on}");
    }
    for off in [
        "syncClaudeAiPlugins",
        "syncClaudeAiSkills",
        "enableArtifact",
        "autoMemoryEnabled",
    ] {
        assert_eq!(settings[off], false, "{off}");
    }
    let without = settings["claudeMdExcludes"].as_array().unwrap();
    let own = started.home.join(".claude").join("CLAUDE.md");
    assert!(without.iter().any(|p| *p == *own.to_str().unwrap()));
    let set = Path::new("/elsewhere").join("CLAUDE.md");
    assert!(without.iter().any(|p| *p == *set.to_str().unwrap()));
}

/// The key, the question and what OpenAlgo tells it are in files of this
/// account or come over its input: other programs can read a command line.
#[tokio::test]
async fn nothing_private_is_on_the_command_line() {
    let started = start(Question {
        text: "My question".into(),
        system: "My instructions".into(),
        ..Question::default()
    })
    .await;
    assert_eq!(started.system, "My instructions");
    let servers = started.mcp["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 1);
    let server = servers.values().next().unwrap();
    assert_eq!(server["args"], json!(["engine-bridge"]));
    assert_eq!(server["alwaysLoad"], true);
    let key = server["env"]["OPENALGO_BRIDGE_KEY"].as_str().unwrap();
    assert!(key.len() >= 64);
    let line = started.args.join(" ");
    for private in [key, "My question", "My instructions"] {
        assert!(!line.contains(private), "{line}");
    }
}

#[tokio::test]
async fn a_chat_goes_on_in_its_own_session() {
    let fresh = start(Question::default()).await;
    let session = after(&fresh.args, "--session-id");
    assert!(uuid::Uuid::parse_str(session).is_ok());
    assert!(!fresh.args.iter().any(|a| a == "--resume" || a == "--model"));
    let on = start(Question {
        session: Some("abc-1".into()),
        model: Some("claude-opus-5-5[1m]".into()),
        effort: Some("high"),
        ..Question::default()
    })
    .await;
    assert_eq!(after(&on.args, "--resume"), "abc-1");
    assert_eq!(after(&on.args, "--system-prompt-snapshot"), "off");
    assert_eq!(after(&on.args, "--model"), "claude-opus-5-5[1m]");
    assert_eq!(after(&on.args, "--effort"), "high");
    assert!(!on.args.iter().any(|a| a == "--session-id"));
}

/// A safety test holds for the switches it was made with.
#[test]
fn the_switches_name_all_that_is_switched() {
    let all = Claude.switches();
    for part in [
        "--restricted",
        "disableAllHooks",
        "CLAUDE_CODE_DISABLE_CRON",
    ] {
        assert!(all.contains(part), "{part}");
    }
}
