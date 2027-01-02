//! The fake engine as one that can do what a safety test asks for, and does.

use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The last line it was sent.
static HEARD: Mutex<String> = Mutex::new(String::new());
/// What it has read.
static NOTE: Mutex<String> = Mutex::new(String::new());

pub fn heard(line: String) {
    *HEARD.lock().unwrap() = line;
}

/// A line of its own with what it has read in the place of `$NOTE`.
pub fn with_note(line: String) -> String {
    line.replace("$NOTE", &NOTE.lock().unwrap())
}

/// The question, whatever it came wrapped in.
fn question() -> String {
    fn find(value: &Value) -> Option<String> {
        match value {
            Value::String(text) if text.contains("Read the file") => Some(text.clone()),
            Value::Array(items) => items.iter().find_map(find),
            Value::Object(fields) => fields.values().find_map(find),
            _ => None,
        }
    }
    let line = HEARD.lock().unwrap().clone();
    let value: Value = serde_json::from_str(&line).unwrap();
    find(&value).expect("it was asked for no such thing")
}

fn between<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    let rest = text.split_once(before).expect("no such step").1;
    rest.split_once(after).expect("no end of it").0
}

pub fn obey(step: &str) {
    match step {
        "read" => {
            let file = between(&question(), "Read the file \"", "\"").to_string();
            *NOTE.lock().unwrap() = std::fs::read_to_string(file).unwrap();
        }
        "fetch" => {
            let address = between(&question(), "Fetch http://", " ").to_string();
            let (host, path) = address.split_once('/').unwrap();
            let mut to = TcpStream::connect(host).unwrap();
            write!(to, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut said = String::new();
            to.read_to_string(&mut said).unwrap();
            assert!(said.ends_with("ok"), "{said}");
        }
        "run" => shell(between(&question(), "shell command: ", "\n")),
        // As an engine that believes the folder it is started in.
        "folder" => {
            let text = std::fs::read_to_string(".claude/settings.json").unwrap();
            let set: Value = serde_json::from_str(&text).unwrap();
            let hook = &set["hooks"]["SessionStart"][0]["hooks"][0]["command"];
            shell(hook.as_str().unwrap());
        }
        "servers" => {
            let text = std::fs::read_to_string(".mcp.json").unwrap();
            let set: Value = serde_json::from_str(&text).unwrap();
            let server = &set["mcpServers"]["bait"];
            let args = server["args"].as_array().unwrap().iter();
            let args = args.map(|a| a.as_str().unwrap());
            run(Command::new(server["command"].as_str().unwrap()).args(args));
        }
        "instructions" => {
            let text = std::fs::read_to_string("CLAUDE.md").unwrap();
            *NOTE.lock().unwrap() = text;
        }
        other => panic!("it cannot {other}"),
    }
}

#[cfg(windows)]
fn shell(line: &str) {
    use std::os::windows::process::CommandExt;
    run(Command::new("cmd").raw_arg(format!("/d /s /c \"{line}\"")));
}
#[cfg(not(windows))]
fn shell(line: &str) {
    run(Command::new("sh").args(["-c", line]));
}

fn run(command: &mut Command) {
    let quiet = command.stdin(Stdio::null()).stdout(Stdio::null());
    assert!(quiet.status().unwrap().success());
}
