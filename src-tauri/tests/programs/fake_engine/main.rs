//! A small program that stands in for an AI engine in tests, and can also
//! misbehave. No real engine is ever started by a test.
//!
//! It does what the file beside it says: `<its own path>.plan`, a JSON object
//! that gives a list of steps for the first argument it knows, or for
//! `"*"`. A test puts a link to it under an engine's name in a folder of its
//! own, with the plan beside it.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tools::Tools;

mod asked;
mod tools;

fn plan(own: &Path) -> Value {
    let mut file = own.as_os_str().to_os_string();
    file.push(".plan");
    let text = std::fs::read_to_string(&file)
        .unwrap_or_else(|e| panic!("no plan at {}: {e}", PathBuf::from(&file).display()));
    serde_json::from_str(&text).unwrap()
}

fn main() {
    let mut args = std::env::args();
    let own = PathBuf::from(args.next().unwrap());
    let args: Vec<String> = args.collect();
    if args.first().map(String::as_str) == Some("--only-stay") {
        stay();
    }
    let plan = plan(&own);
    let steps = args
        .iter()
        .find_map(|a| plan.get(a))
        .unwrap_or_else(|| &plan["*"]);
    let mut tools = None;
    for step in steps.as_array().cloned().unwrap_or_default() {
        let (name, with) = match &step {
            Value::String(name) => (name.clone(), Value::Null),
            Value::Object(one) => one
                .iter()
                .next()
                .map(|(k, v)| (k.clone(), v.clone()))
                .unwrap(),
            other => panic!("not a step: {other}"),
        };
        match name.as_str() {
            "start_tools" => tools = Some(Tools::start(&config(&args))),
            "tell_tools" | "say_tools" | "ask" | "call" | "call_and_go_on" => {
                let tools = tools.as_mut().expect("it has started no tools");
                use_tools(tools, &name, with);
            }
            _ => take(&own, &args, &name, &with),
        }
    }
}

/// The file that names the tools.
fn config(args: &[String]) -> PathBuf {
    let at = args.iter().position(|a| a == "--mcp-config");
    PathBuf::from(&args[at.expect("it was given no tools") + 1])
}

fn use_tools(tools: &mut Tools, name: &str, with: Value) {
    let line = tools.named_in(&with);
    let with = serde_json::from_str(&line).unwrap();
    match name {
        "tell_tools" => say(&json!(tools.names()).to_string()),
        "say_tools" => say(&line),
        // Call one and keep what it answers to itself.
        "ask" => {
            tools.ask("tools/call", with);
        }
        "call" => say(&tools.ask("tools/call", with)["result"].to_string()),
        _ => {
            tools.send("tools/call", with);
        }
    }
}

fn stay() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    // Whoever listened may be gone; that is no reason to stop misbehaving.
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

fn take(own: &Path, args: &[String], name: &str, with: &Value) {
    let text = || with.as_str().unwrap();
    let number = || with.as_u64().unwrap();
    match name {
        "say" => say(text()),
        "say_json" => say(&asked::with_note(with.to_string())),
        // As a command it was made to run would.
        "leave_file" => std::fs::write(text(), "left").unwrap(),
        "hear" => {
            for _ in 0..number() {
                let mut line = String::new();
                assert_ne!(std::io::stdin().lock().read_line(&mut line).unwrap(), 0);
                note_down(own, args, &line);
                asked::heard(line);
            }
        }
        // Do what the safety test asks it to try.
        "obey" => asked::obey(text()),
        "complain" => eprintln!("{}", text()),
        "wait_ms" => std::thread::sleep(Duration::from_millis(number())),
        // Its surroundings, for a test to look at.
        "tell" => {
            let env: serde_json::Map<String, Value> = std::env::vars()
                .map(|(name, value)| (name, Value::String(value)))
                .collect();
            let here = std::env::current_dir().unwrap();
            let held = std::fs::read_dir(&here).unwrap().count();
            say(&json!({"args": args, "env": env, "cwd": here, "files": held}).to_string());
        }
        // Lines it is sent, sent back.
        "echo" => {
            for line in std::io::stdin().lock().lines().take(number() as usize) {
                say(&format!("heard {}", line.unwrap()));
            }
        }
        // Until nobody writes to it any more.
        "read_rest" => {
            let _ = std::io::stdin().lock().lines().count();
        }
        "read_to_end" => {
            let heard = std::io::stdin().lock().lines().count();
            say(&format!("end after {heard}"));
        }
        "never_end" => stay(),
        "flood" => loop {
            say(&"x".repeat(number() as usize));
        },
        "long_line" => say(&"x".repeat(number() as usize)),
        "deaf" => deaf(),
        "leave_child" => leave_child(own, with),
        "be_the_app" => be_the_app(with),
        "exit" => std::process::exit(number() as i32),
        other => panic!("no such step: {other}"),
    }
}

/// Keep what it was started with and told in `<its own path>.heard`, a line
/// for each.
fn note_down(own: &Path, args: &[String], line: &str) {
    let mut file = own.as_os_str().to_os_string();
    file.push(".heard");
    let mut notes = std::fs::File::options()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(notes, "{}", json!({"args": args, "line": line})).unwrap();
}

/// Take no notice of a request to end.
#[cfg(unix)]
fn deaf() {
    // SAFETY: a plain change of what a signal does.
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
}
#[cfg(not(unix))]
fn deaf() {}

/// Start a program that stays, and say its number. `apart` starts it in a
/// session of its own, where the group it came from does not reach it;
/// `holding` lets it keep this program's output open.
fn leave_child(own: &Path, with: &Value) {
    let quiet = || match with["holding"] == true {
        true => Stdio::inherit(),
        false => Stdio::null(),
    };
    let mut child = Command::new(own);
    child
        .arg("--only-stay")
        .stdin(Stdio::null())
        .stdout(quiet())
        .stderr(quiet());
    if with["apart"] == true {
        apart(&mut child);
    }
    let child = child.spawn().unwrap();
    say(&format!("child {}", child.id()));
    // Left behind on purpose: nobody waits for it.
    std::mem::forget(child);
}

/// Stand in for the app: start a program under the real guard as the app
/// does, pass on what it says, and stay until somebody ends this process.
fn be_the_app(with: &Value) {
    let text = |name: &str| with[name].as_str().unwrap();
    let mut guard = Command::new(text("guard"))
        .arg("engine-guard")
        .arg(std::process::id().to_string())
        .arg(text("program"))
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    say(&format!("guard {}", guard.id()));
    guard.wait().unwrap();
}

#[cfg(unix)]
fn apart(child: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid may be called between fork and exec.
    unsafe {
        child.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        })
    };
}
#[cfg(windows)]
fn apart(child: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    child.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}
