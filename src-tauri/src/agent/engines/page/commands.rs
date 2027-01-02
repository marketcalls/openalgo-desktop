//! The commands the page shows for a trader to type: their engine is signed in
//! and out, and installed, in a terminal and never by OpenAlgo.

use crate::agent::engines::spec::Spec;
use serde_json::{json, Map, Value};
use std::path::Path;

/// The shell the page names for them.
pub const SHELL: &str = if cfg!(windows) { "powershell" } else { "sh" };

/// The sign-in and the sign-out of the program at `path`, and on Windows how
/// each is written for Command Prompt.
pub fn of(spec: &Spec, path: &Path) -> Value {
    let program = path.to_string_lossy();
    let (sign_in, prompt_in) = written(&program, spec.sign_in, cfg!(windows));
    let (sign_out, prompt_out) = written(&program, spec.sign_out, cfg!(windows));
    let mut forms = Map::new();
    for (shown, prompt) in [(&sign_in, prompt_in), (&sign_out, prompt_out)] {
        forms.extend(prompt.map(|prompt| (shown.clone(), json!(prompt))));
    }
    json!({
        "sign_in_command": sign_in,
        "sign_out_command": sign_out,
        "command_prompt_forms": forms,
    })
}

/// A command for the trader's shell, and the same for Command Prompt where
/// that reads it in another way. The program's path is quoted whole, so
/// nothing in it is run.
fn written(program: &str, words: &str, windows: bool) -> (String, Option<String>) {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if windows {
        let quoted = program.replace('\'', "''");
        return (
            format!("& '{quoted}' {words}"),
            Some(format!("\"{program}\" {words}")),
        );
    }
    let quoted = match program.chars().all(plain) {
        true => program.to_string(),
        false => format!("'{}'", program.replace('\'', r"'\''")),
    };
    (format!("{quoted} {words}"), None)
}

#[cfg(test)]
mod tests;
